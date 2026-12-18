use serde::{Deserialize, Serialize};

use crate::{SearchHit, SourceReference};

/// Evidence kinds remain explicit throughout consolidation. Graph confidence is
/// never represented as a document relevance or RRF score.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    DocumentChunk(DocumentChunkEvidence),
    GraphFact(GraphFactEvidence),
    GraphPath(GraphPathEvidence),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentChunkEvidence {
    pub hit: SearchHit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphApproval {
    Approved,
    Pending,
    Rejected,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphFactEvidence {
    pub workspace_id: String,
    pub fact_id: String,
    pub subject_id: String,
    pub subject_label: String,
    pub relation: String,
    pub object_id: String,
    pub object_label: String,
    pub approval: GraphApproval,
    pub confidence: Option<f64>,
    pub product: Option<String>,
    pub release: Option<String>,
    /// GraphBuilder source/index + external chunk identifiers.
    pub supporting_chunks: Vec<GraphChunkReference>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphPathEvidence {
    pub workspace_id: String,
    pub path_id: String,
    pub node_ids: Vec<String>,
    pub edges: Vec<GraphPathEdge>,
    pub approval: GraphApproval,
    pub product: Option<String>,
    pub release: Option<String>,
    pub supporting_chunks: Vec<GraphChunkReference>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphPathEdge {
    pub fact_id: String,
    pub subject_id: String,
    pub relation: String,
    pub object_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphChunkReference {
    pub source_index: String,
    pub external_chunk_id: String,
    pub document_id: Option<String>,
}

/// A common provenance reference for consumers that need to inspect where a
/// document result originated without flattening graph evidence into a chunk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentProvenance {
    pub source: SourceReference,
}

impl Evidence {
    /// Only approved graph facts/paths may be exposed as trusted graph evidence.
    /// Pending/rejected/unknown items can still be retained for diagnostics.
    pub fn is_approved_graph_evidence(&self) -> bool {
        match self {
            Evidence::DocumentChunk(_) => false,
            Evidence::GraphFact(fact) => fact.approval == GraphApproval::Approved,
            Evidence::GraphPath(path) => path.approval == GraphApproval::Approved,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn graph_fact_keeps_relation_direction_and_external_chunk_identity() {
        let fact = GraphFactEvidence {
            workspace_id: "siemens-nx".into(),
            fact_id: "fact-1".into(),
            subject_id: "topic-1".into(),
            subject_label: "Install NX".into(),
            relation: "documentedForRelease".into(),
            object_id: "release-2612".into(),
            object_label: "2612".into(),
            approval: GraphApproval::Approved,
            confidence: Some(0.91),
            product: Some("NX".into()),
            release: Some("2612".into()),
            supporting_chunks: vec![GraphChunkReference {
                source_index: "nx-docs".into(),
                external_chunk_id: "chunk-42".into(),
                document_id: Some("doc-9".into()),
            }],
        };
        let value = serde_json::to_value(Evidence::GraphFact(fact.clone())).unwrap();
        assert_eq!(
            value["graph_fact"]["relation"],
            json!("documentedForRelease")
        );
        assert_eq!(
            value["graph_fact"]["supporting_chunks"][0]["external_chunk_id"],
            json!("chunk-42")
        );
        assert!(Evidence::GraphFact(fact).is_approved_graph_evidence());
    }

    #[test]
    fn pending_graph_fact_is_not_approved_evidence() {
        let fact = GraphFactEvidence {
            workspace_id: "ws".into(),
            fact_id: "f".into(),
            subject_id: "s".into(),
            subject_label: "Subject".into(),
            relation: "relatedTo".into(),
            object_id: "o".into(),
            object_label: "Object".into(),
            approval: GraphApproval::Pending,
            confidence: Some(0.99),
            product: None,
            release: None,
            supporting_chunks: vec![],
        };
        assert!(!Evidence::GraphFact(fact).is_approved_graph_evidence());
    }

    #[test]
    fn graph_paths_keep_ordered_edges_and_are_separate_from_document_scores() {
        let path = GraphPathEvidence {
            workspace_id: "ws".into(),
            path_id: "p1".into(),
            node_ids: vec!["a".into(), "b".into(), "c".into()],
            edges: vec![
                GraphPathEdge {
                    fact_id: "f1".into(),
                    subject_id: "a".into(),
                    relation: "uses".into(),
                    object_id: "b".into(),
                },
                GraphPathEdge {
                    fact_id: "f2".into(),
                    subject_id: "b".into(),
                    relation: "requires".into(),
                    object_id: "c".into(),
                },
            ],
            approval: GraphApproval::Approved,
            product: Some("NX".into()),
            release: Some("2612".into()),
            supporting_chunks: vec![],
        };
        let evidence = Evidence::GraphPath(path);
        assert!(evidence.is_approved_graph_evidence());
        let value = serde_json::to_value(evidence).unwrap();
        assert_eq!(
            value["graph_path"]["edges"][1]["relation"],
            json!("requires")
        );
        assert!(value["graph_path"].get("cross_index_rrf_score").is_none());
    }
}
