import pytest

from cuberag.config import ClientConfig

YAML = r"""
client_id: siemens
defaults: { candidates_per_index: 20, final_top_k: 10, rerank_pool_cap: 150 }
indexes:
  - id: designcenter
    azure_index: dc-index
    product: Designcenter
    release: "*"
    release_filter: true
    fields: { chunk_id: chunk_id, content: content, title: title, book_title: book_title,
              release: sc_release_version, language: language, vector: embedding }
    filterable_fields: [book_title, sc_release_version, language, application]
    collection_fields: [application]
  - id: nx-2612
    azure_index: nx-2612-index
    product: NX
    release: "2612"
    fields: { chunk_id: chunk_id, content: content, book_title: book_title, language: language, vector: embedding }
    filterable_fields: [book_title, language]
  - id: nx-2506
    azure_index: nx-2506-index
    product: NX
    release: "2506"
    fields: { chunk_id: chunk_id, content: content }
  - id: kb
    azure_index: kb-index
    product: KB
    release: "*"
    fields: { chunk_id: chunk_id, content: content, book_title: book_title }
    filterable_fields: [book_title]
  - id: sxa
    azure_index: sxa-index
    product: SXA
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
  - id: polarion
    azure_index: polarion-index
    product: Polarion
    release: "*"
    enabled: false
    fields: { chunk_id: chunk_id, content: content }
  - id: teamcenter
    azure_index: tc-index
    product: Teamcenter
    release: "*"
    fields: { chunk_id: chunk_id, content: content }
routing:
  - product: Designcenter
    additional_indexes: [nx-2612, sxa, kb, polarion]
  - product: Designcenter
    release: "2506"
    additional_indexes: [nx-2506, kb]
filters:
  - scope: index
    index: kb
    field: book_title
    exclude: ["Legacy Guide"]
"""


@pytest.fixture
def config() -> ClientConfig:
    return ClientConfig.from_yaml(YAML)
