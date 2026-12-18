//! Client-scoped retrieval configuration.
//!
//! One file per client. It lists the Azure AI Search indexes (all on one search
//! service), which products/releases they hold, which products also search
//! additional indexes, and default include/exclude metadata filters.
//! Products without a routing rule search only their own index.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::{collections::HashSet, fs, path::Path};

#[derive(Debug, Clone, Deserialize)]
pub struct ClientConfig {
    pub client_id: String,
    #[serde(default)]
    pub defaults: RetrievalDefaults,
    pub indexes: Vec<IndexDef>,
    /// Optional. Only products that need additional indexes have a rule.
    #[serde(default)]
    pub routing: Vec<RoutingRule>,
    /// Optional default include/exclude filters set by the client.
    #[serde(default)]
    pub filters: Vec<FilterRule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RetrievalDefaults {
    #[serde(default = "default_candidates")]
    pub candidates_per_index: usize,
    #[serde(default = "default_final_top_k")]
    pub final_top_k: usize,
    /// Maximum merged pool size sent to the final reranker.
    #[serde(default = "default_rerank_pool")]
    pub rerank_pool_cap: usize,
}

fn default_candidates() -> usize {
    20
}
fn default_final_top_k() -> usize {
    10
}
fn default_rerank_pool() -> usize {
    150
}

impl Default for RetrievalDefaults {
    fn default() -> Self {
        Self {
            candidates_per_index: default_candidates(),
            final_top_k: default_final_top_k(),
            rerank_pool_cap: default_rerank_pool(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct IndexDef {
    /// Stable logical ID used in routing rules and responses.
    pub id: String,
    /// Physical Azure AI Search index name.
    pub azure_index: String,
    pub product: String,
    /// Release this index holds, or "*" for release-independent content (KB, SXA...).
    pub release: String,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    pub fields: FieldMapping,
    /// Fields callers may filter on. Anything else is rejected (prevents OData injection).
    #[serde(default)]
    pub filterable_fields: Vec<String>,
    /// Filterable fields that are StringCollection (application, taskEnvironment...).
    #[serde(default)]
    pub collection_fields: Vec<String>,
    /// For multi-release indexes (release "*"): filter the primary search by the
    /// requested release on `fields.release`. Never applied to additional indexes.
    #[serde(default)]
    pub release_filter: bool,
}

fn enabled_default() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct FieldMapping {
    pub chunk_id: String,
    pub content: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub book_title: Option<String>,
    /// Filterable release field, e.g. sc_release_version (not `release`, which is not filterable).
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub vector: Option<String>,
}

/// "When the request is for `product` (optionally only for `release`), also search these indexes."
#[derive(Debug, Clone, Deserialize)]
pub struct RoutingRule {
    pub product: String,
    /// None = applies to every release of the product. A release-specific rule wins.
    #[serde(default)]
    pub release: Option<String>,
    /// Logical index IDs, searched in this order after the primary index.
    pub additional_indexes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FilterScope {
    /// Only the index named in `index` (default: safer, titles usually belong to one index).
    #[default]
    Index,
    /// Every index searched for the request.
    All,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FilterRule {
    /// Restrict the rule to requests for this product. None = all products.
    #[serde(default)]
    pub product: Option<String>,
    #[serde(default)]
    pub scope: FilterScope,
    /// Required when scope is `index`.
    #[serde(default)]
    pub index: Option<String>,
    pub field: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

pub(crate) fn norm(value: &str) -> String {
    value.trim().to_lowercase()
}

impl ClientConfig {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let raw = fs::read_to_string(path.as_ref()).context("read client config")?;
        Self::from_yaml(&raw)
    }

    pub fn from_yaml(raw: &str) -> Result<Self> {
        let config: Self = serde_yaml::from_str(raw).context("parse client config YAML")?;
        config.validate()?;
        Ok(config)
    }

    pub fn index(&self, id: &str) -> Option<&IndexDef> {
        self.indexes.iter().find(|i| i.id == id)
    }

    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(!self.client_id.trim().is_empty(), "client_id is required");
        anyhow::ensure!(
            !self.indexes.is_empty(),
            "config must list at least one index"
        );
        anyhow::ensure!(
            self.defaults.candidates_per_index > 0 && self.defaults.final_top_k > 0,
            "candidates_per_index and final_top_k must be positive"
        );

        let mut ids = HashSet::new();
        let mut product_releases = HashSet::new();
        for idx in &self.indexes {
            anyhow::ensure!(ids.insert(idx.id.clone()), "duplicate index id: {}", idx.id);
            anyhow::ensure!(
                !idx.azure_index.trim().is_empty()
                    && !idx.product.trim().is_empty()
                    && !idx.release.trim().is_empty(),
                "index {} needs azure_index, product and release",
                idx.id
            );
            anyhow::ensure!(
                !idx.fields.chunk_id.is_empty() && !idx.fields.content.is_empty(),
                "index {} must map chunk_id and content",
                idx.id
            );
            for c in &idx.collection_fields {
                anyhow::ensure!(
                    idx.filterable_fields.contains(c),
                    "collection field {} on {} must also be in filterable_fields",
                    c,
                    idx.id
                );
            }
            if idx.release_filter {
                anyhow::ensure!(
                    idx.fields
                        .release
                        .as_ref()
                        .is_some_and(|f| idx.filterable_fields.contains(f)),
                    "index {} sets release_filter but fields.release is missing or not filterable",
                    idx.id
                );
            }
            if idx.enabled {
                anyhow::ensure!(
                    product_releases.insert((norm(&idx.product), norm(&idx.release))),
                    "two enabled indexes for product {} release {}",
                    idx.product,
                    idx.release
                );
            }
        }

        let mut rule_keys = HashSet::new();
        for rule in &self.routing {
            anyhow::ensure!(
                rule_keys.insert((norm(&rule.product), rule.release.as_deref().map(norm))),
                "duplicate routing rule for product {} release {:?}",
                rule.product,
                rule.release
            );
            for id in &rule.additional_indexes {
                anyhow::ensure!(
                    ids.contains(id),
                    "routing rule for {} names unknown index {}",
                    rule.product,
                    id
                );
            }
        }

        for f in &self.filters {
            anyhow::ensure!(
                !f.include.is_empty() || !f.exclude.is_empty(),
                "filter on {} has neither include nor exclude",
                f.field
            );
            let targets: Vec<&IndexDef> = match f.scope {
                FilterScope::Index => {
                    let id = f.index.as_deref().with_context(|| {
                        format!("index-scoped filter on {} must name an index", f.field)
                    })?;
                    vec![self
                        .index(id)
                        .with_context(|| format!("filter names unknown index {id}"))?]
                }
                FilterScope::All => self.indexes.iter().collect(),
            };
            for idx in targets {
                anyhow::ensure!(
                    idx.filterable_fields.iter().any(|x| x == &f.field),
                    "field {} is not filterable on index {}",
                    f.field,
                    idx.id
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_in_example_config_is_valid() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config/client.example.yaml"
        );
        let config = ClientConfig::load(path).unwrap();
        assert_eq!(config.defaults.candidates_per_index, 20);
        assert!(config.index("designcenter").unwrap().release_filter);
    }

    #[test]
    fn collection_field_must_be_filterable() {
        let yaml = r#"
client_id: c
indexes:
  - id: a
    azure_index: a
    product: A
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
    collection_fields: [application]
"#;
        assert!(ClientConfig::from_yaml(yaml).is_err());
    }
}
