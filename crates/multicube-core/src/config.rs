use anyhow::{Context, Result};
use serde::Deserialize;
use std::{collections::HashSet, fs, path::Path};

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    pub azure_search: AzureSearchSettings,
    pub defaults: RetrievalDefaults,
    pub indexes: Vec<IndexConfig>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct AzureSearchSettings {
    pub endpoint_env: String,
    pub api_key_env: String,
    pub api_version: String,
    pub timeout_seconds: u64,
}
#[derive(Debug, Clone, Deserialize)]
pub struct RetrievalDefaults {
    pub candidates_per_index: usize,
    pub final_top_k: usize,
    pub cross_index_rrf_k: usize,
    pub cohere_model: String,
}
#[derive(Debug, Clone, Deserialize)]
pub struct IndexConfig {
    pub name: String,
    pub product: String,
    pub release: String,
    pub kind: String,
    pub enabled: bool,
    pub priority: i32,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub routing_keywords: Vec<String>,
    pub fields: FieldMapping,
    #[serde(default)]
    pub vector_query: bool,
    pub semantic_configuration: Option<String>,
    pub static_filter: Option<String>,
    #[serde(default)]
    pub applies_to: Vec<String>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct FieldMapping {
    pub id: String,
    pub text: String,
    pub title: Option<String>,
    pub url: Option<String>,
    pub product: Option<String>,
    pub release: Option<String>,
    pub vector: Option<String>,
}

impl Catalog {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let raw = fs::read_to_string(path.as_ref()).context("read index catalog")?;
        let catalog: Self = serde_yaml::from_str(&raw).context("parse index catalog YAML")?;
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(!self.indexes.is_empty(), "catalog must contain at least one index");
        let mut names = HashSet::new();
        for idx in &self.indexes {
            anyhow::ensure!(names.insert(idx.name.to_lowercase()), "duplicate index name: {}", idx.name);
            anyhow::ensure!(!idx.name.is_empty() && !idx.product.is_empty(), "index name and product are required");
            anyhow::ensure!(idx.fields.id != "" && idx.fields.text != "", "index {} must map id and text fields", idx.name);
            anyhow::ensure!(["base", "patch", "custom"].contains(&idx.kind.as_str()), "invalid kind on {}", idx.name);
            if idx.vector_query {
                anyhow::ensure!(idx.fields.vector.is_some(), "index {} enables vector query but has no vector field", idx.name);
            }
        }
        Ok(())
    }
}
