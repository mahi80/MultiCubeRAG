"""Routing and filters.

Product + release from the payload pick the primary index; an optional client routing
rule adds more indexes; client and request include/exclude filters become one OData
`$filter` per index. Nothing is inferred from query text.
"""

from __future__ import annotations

from dataclasses import dataclass, field

from .config import ClientConfig, FilterScope, IndexDef, norm
from .models import IndexRole, QueryRequest, RetrievalPlan, SelectedIndex, SkippedIndex

MAX_FILTER_VALUES = 100
MAX_VALUE_LEN = 512
MAX_TOP_K = 100


class PlanError(Exception):
    status_code = 400
    error = "invalid_request"


class InvalidRequest(PlanError):
    pass


class NotConfigured(PlanError):
    status_code = 404
    error = "not_configured"


@dataclass
class _FieldFilter:
    """Includes intersect (each narrows); excludes union. Exclude beats include."""

    includes: list[set[str]] = field(default_factory=list)
    excludes: set[str] = field(default_factory=set)

    def add(self, include: list[str], exclude: list[str]) -> None:
        if include:
            self.includes.append(set(include))
        self.excludes.update(exclude)

    def effective_include(self) -> set[str] | None:
        """None = no include constraint; empty set = nothing allowed."""
        if not self.includes:
            return None
        allowed = set.intersection(*self.includes)
        return allowed - self.excludes


def quote(value: str) -> str:
    return "'" + value.replace("'", "''") + "'"


def _in_list(var: str, values: set[str]) -> str:
    joined = "|".join(v.replace("'", "''") for v in sorted(values))
    return f"search.in({var}, '{joined}', '|')"


def _membership(idx: IndexDef, fld: str, values: set[str]) -> str:
    if fld in idx.collection_fields:
        return f"{fld}/any(v: {_in_list('v', values)})"
    return _in_list(fld, values)


def chunk_id_filter(idx: IndexDef, chunk_ids: list[str]) -> str:
    """Filter to fetch specific chunks (graph hydration). Combine with the plan's odata_filter."""
    return _in_list(idx.fields.chunk_id, set(chunk_ids))


def _validate_values(fld: str, values: list[str]) -> None:
    if len(values) > MAX_FILTER_VALUES:
        raise InvalidRequest(f"filter on {fld} has more than {MAX_FILTER_VALUES} values")
    for v in values:
        if not v.strip() or len(v) > MAX_VALUE_LEN:
            raise InvalidRequest(f"filter on {fld} has an empty or over-long value")
        if "|" in v:
            raise InvalidRequest(f"filter values on {fld} must not contain '|'")


def _select_primary(config: ClientConfig, req: QueryRequest) -> IndexDef:
    product = norm(req.product)
    candidates = [i for i in config.indexes if i.enabled and norm(i.product) == product]
    if not candidates:
        raise NotConfigured(f"no index configured for product {req.product}")
    wildcard = next((i for i in candidates if i.release == "*"), None)
    if req.release:
        exact = next((i for i in candidates if norm(i.release) == norm(req.release)), None)
        if exact or wildcard:
            return exact or wildcard  # type: ignore[return-value]
        raise NotConfigured(f"no index configured for {req.product} release {req.release}")
    if wildcard:
        return wildcard
    if len(candidates) == 1:
        return candidates[0]
    raise InvalidRequest(f"{req.product} has several release indexes; release is required")


def plan_query(config: ClientConfig, req: QueryRequest) -> RetrievalPlan:
    if not req.query.strip():
        raise InvalidRequest("query must contain non-whitespace text")
    if not req.product.strip():
        raise InvalidRequest("product is required")
    top_k = req.top_k if req.top_k is not None else config.defaults.final_top_k
    if not 1 <= top_k <= MAX_TOP_K:
        raise InvalidRequest(f"top_k must be between 1 and {MAX_TOP_K}")

    primary = _select_primary(config, req)
    warnings: list[str] = []
    skipped: list[SkippedIndex] = []

    # Release-specific rule wins over product-wide. No rule = primary only.
    product = norm(req.product)
    release = norm(req.release) if req.release else None
    rule = None
    if release:
        rule = next(
            (r for r in config.routing if norm(r.product) == product and r.release and norm(r.release) == release), None
        )
    if rule is None:
        rule = next((r for r in config.routing if norm(r.product) == product and r.release is None), None)

    chosen: list[tuple[IndexDef, IndexRole]] = [(primary, IndexRole.PRIMARY)]
    if rule:
        for index_id in rule.additional_indexes:
            idx = config.index(index_id)
            assert idx is not None  # validated at load
            if any(c.id == idx.id for c, _ in chosen):
                continue
            if not idx.enabled:
                skipped.append(SkippedIndex(id=idx.id, reason="index disabled in client config"))
                continue
            chosen.append((idx, IndexRole.ADDITIONAL))
    chosen_ids = {c.id for c, _ in chosen}

    per_index: dict[str, dict[str, _FieldFilter]] = {}

    def add(index_id: str, fld: str, include: list[str], exclude: list[str]) -> None:
        per_index.setdefault(index_id, {}).setdefault(fld, _FieldFilter()).add(include, exclude)

    for f in config.filters:
        if f.product and norm(f.product) != product:
            continue
        for idx, _ in chosen:
            applies = (f.index == idx.id) if f.scope == FilterScope.INDEX else (f.field in idx.filterable_fields)
            if applies:
                add(idx.id, f.field, f.include, f.exclude)

    for f in req.filters:
        if not f.include and not f.exclude:
            raise InvalidRequest(f"filter on {f.field} has neither include nor exclude")
        _validate_values(f.field, f.include)
        _validate_values(f.field, f.exclude)
        scope = norm(f.scope) if f.scope else "index"
        if scope == "index":
            if not f.index:
                raise InvalidRequest(f'filter on {f.field} needs `index` (or scope "all")')
            idx = config.index(f.index)
            if idx is None:
                raise InvalidRequest(f"filter names unknown index {f.index}")
            if f.field not in idx.filterable_fields:
                raise InvalidRequest(f"field {f.field} is not filterable on index {f.index}")
            if f.index not in chosen_ids:
                warnings.append(f"filter for index {f.index} ignored: index not searched for this product")
                continue
            add(f.index, f.field, f.include, f.exclude)
        elif scope == "all":
            for idx, _ in chosen:
                if f.field in idx.filterable_fields:
                    add(idx.id, f.field, f.include, f.exclude)
                else:
                    warnings.append(f"field {f.field} not filterable on index {idx.id}; filter not applied there")
        else:
            raise InvalidRequest(f"unknown filter scope {f.scope}")

    selected: list[SelectedIndex] = []
    for idx, role in chosen:
        clauses: list[str] = []
        if role == IndexRole.PRIMARY and idx.release_filter and idx.fields.release and req.release:
            clauses.append(f"{idx.fields.release} eq {quote(req.release)}")
        if idx.fields.language and req.language and idx.fields.language in idx.filterable_fields:
            clauses.append(f"{idx.fields.language} eq {quote(req.language)}")

        skip_reason = None
        for fld, flt in sorted(per_index.get(idx.id, {}).items()):
            include = flt.effective_include()
            if include is not None:
                if not include:
                    skip_reason = f"include/exclude filters on {fld} leave nothing to search"
                    break
                clauses.append(_membership(idx, fld, include))
            elif flt.excludes:
                clauses.append(f"not {_membership(idx, fld, flt.excludes)}")
        if skip_reason:
            skipped.append(SkippedIndex(id=idx.id, reason=skip_reason))
            continue

        selected.append(
            SelectedIndex(
                id=idx.id,
                azure_index=idx.azure_index,
                product=idx.product,
                release=idx.release,
                role=role,
                odata_filter=" and ".join(f"({c})" for c in clauses) or None,
            )
        )

    return RetrievalPlan(
        client_id=config.client_id,
        product=primary.product,
        release=req.release,
        candidates_per_index=config.defaults.candidates_per_index,
        final_top_k=top_k,
        selected_indexes=selected,
        skipped_indexes=skipped,
        warnings=warnings,
    )
