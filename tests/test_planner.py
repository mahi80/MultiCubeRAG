from pathlib import Path

import pytest
from conftest import YAML

from cuberag.config import ClientConfig
from cuberag.models import IndexRole, QueryRequest, RequestFilter
from cuberag.planner import InvalidRequest, NotConfigured, plan_query


def req(product, release=None, **kw):
    return QueryRequest(query="procurement in BOM", product=product, release=release, **kw)


def ids(plan):
    return [i.id for i in plan.selected_indexes]


def filter_of(plan, index_id):
    return next(i.odata_filter for i in plan.selected_indexes if i.id == index_id)


def test_example_config_is_valid():
    cfg = ClientConfig.load(Path(__file__).parents[1] / "config" / "client.example.yaml")
    assert cfg.index("designcenter").release_filter


def test_product_without_rule_searches_only_its_own_index(config):
    assert ids(plan_query(config, req("Teamcenter", "2612"))) == ["teamcenter"]


def test_rule_adds_indexes_in_order_and_skips_disabled(config):
    plan = plan_query(config, req("Designcenter", "2612"))
    assert ids(plan) == ["designcenter", "nx-2612", "sxa", "kb"]
    assert plan.selected_indexes[0].role == IndexRole.PRIMARY
    assert plan.skipped_indexes[0].id == "polarion"


def test_release_specific_rule_wins(config):
    assert ids(plan_query(config, req("Designcenter", "2506"))) == ["designcenter", "nx-2506", "kb"]


def test_query_text_never_selects_a_product(config):
    r = req("Teamcenter")
    r.query = "How do I fetch the latest NX sketch from Designcenter?"
    assert ids(plan_query(config, r)) == ["teamcenter"]


def test_product_match_is_exact(config):
    with pytest.raises(NotConfigured):
        plan_query(config, req("N"))


def test_multi_release_product_needs_release(config):
    with pytest.raises(InvalidRequest):
        plan_query(config, req("NX"))


def test_release_filter_only_on_primary(config):
    plan = plan_query(config, req("Designcenter", "2612"))
    assert filter_of(plan, "designcenter") == "(sc_release_version eq '2612')"
    assert filter_of(plan, "sxa") is None


def test_client_exclude_is_per_index(config):
    plan = plan_query(config, req("Designcenter", "2612"))
    assert filter_of(plan, "kb") == "(not search.in(book_title, 'Legacy Guide', '|'))"
    assert filter_of(plan, "nx-2612") is None


def test_include_minus_exclude(config):
    f = RequestFilter(field="book_title", include=["BOM Guide", "Procurement Guide", "Legacy Guide"], index="kb")
    plan = plan_query(config, req("Designcenter", "2612", filters=[f]))
    assert filter_of(plan, "kb") == "(search.in(book_title, 'BOM Guide|Procurement Guide', '|'))"


def test_request_cannot_reinclude_excluded_and_empty_skips_index(config):
    f = RequestFilter(field="book_title", include=["Legacy Guide"], index="kb")
    plan = plan_query(config, req("Designcenter", "2612", filters=[f]))
    assert "kb" not in ids(plan)
    assert any(s.id == "kb" for s in plan.skipped_indexes)


def test_scope_all_applies_where_filterable_and_escapes_quotes(config):
    f = RequestFilter(field="book_title", exclude=["O'Brien Notes"], scope="all")
    plan = plan_query(config, req("Designcenter", "2612", filters=[f]))
    assert filter_of(plan, "nx-2612") == "(not search.in(book_title, 'O''Brien Notes', '|'))"
    assert any("sxa" in w for w in plan.warnings)


def test_collection_fields_use_any(config):
    f = RequestFilter(field="application", include=["Modeling"], index="designcenter")
    plan = plan_query(config, req("Designcenter", "2612", filters=[f]))
    assert filter_of(plan, "designcenter") == (
        "(sc_release_version eq '2612') and (application/any(v: search.in(v, 'Modeling', '|')))"
    )


@pytest.mark.parametrize(
    "flt",
    [
        RequestFilter(field="content", include=["x"], index="kb"),
        RequestFilter(field="book_title", include=["a|b"], index="kb"),
        RequestFilter(field="book_title", include=["x"]),
        RequestFilter(field="book_title", include=["x"], scope="weird", index="kb"),
    ],
)
def test_unsafe_or_malformed_filters_rejected(config, flt):
    with pytest.raises(InvalidRequest):
        plan_query(config, req("Designcenter", "2612", filters=[flt]))


def test_config_rejects_unknown_routing_index():
    with pytest.raises(ValueError):
        ClientConfig.from_yaml(YAML.replace("[nx-2506, kb]", "[nx-9999]"))


def test_config_rejects_non_filterable_collection_field():
    with pytest.raises(ValueError):
        ClientConfig.from_yaml(YAML.replace("collection_fields: [application]", "collection_fields: [hierarchy]"))
