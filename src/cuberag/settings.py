"""Runtime settings from environment variables. Values like `<placeholder>` count as unset."""

from __future__ import annotations

import os
from dataclasses import dataclass


def _env(name: str, default: str | None = None) -> str | None:
    value = os.environ.get(name, default)
    if value is None:
        return None
    value = value.strip()
    if not value or (value.startswith("<") and value.endswith(">")):
        return None
    return value


@dataclass(frozen=True)
class Settings:
    client_config_path: str = "config/client.example.yaml"
    config_reload_seconds: float = 300.0

    # One Azure AI Search service for all indexes. No key = Entra ID (az login / managed identity).
    search_endpoint: str | None = None
    search_api_key: str | None = None
    search_api_version: str = "2024-07-01"

    # Azure OpenAI query embedding. Deployment left as a placeholder until confirmed.
    openai_endpoint: str | None = None
    openai_api_key: str | None = None
    openai_embedding_deployment: str | None = None
    openai_api_version: str = "2024-10-21"
    openai_embedding_dimensions: int | None = None

    # Cohere rerank (Cohere API or an Azure AI Foundry Cohere deployment).
    cohere_endpoint: str | None = None
    cohere_api_key: str | None = None
    cohere_rerank_path: str = "/v2/rerank"
    cohere_rerank_model: str = "rerank-v3.5"
    cohere_timeout_seconds: float = 15.0

    # GraphBuilder (ontology). Bearer token, or an Entra scope when GraphBuilder runs with OIDC.
    graphbuilder_url: str | None = None
    graphbuilder_token: str | None = None
    graphbuilder_entra_scope: str | None = None

    @classmethod
    def from_env(cls) -> Settings:
        dims = _env("AZURE_OPENAI_EMBEDDING_DIMENSIONS")
        return cls(
            client_config_path=_env("CUBERAG_CLIENT_CONFIG", cls.client_config_path) or cls.client_config_path,
            config_reload_seconds=float(_env("CUBERAG_CONFIG_RELOAD_SECONDS", "300") or 300),
            search_endpoint=_env("AZURE_SEARCH_ENDPOINT"),
            search_api_key=_env("AZURE_SEARCH_API_KEY"),
            search_api_version=_env("AZURE_SEARCH_API_VERSION", cls.search_api_version) or cls.search_api_version,
            openai_endpoint=_env("AZURE_OPENAI_ENDPOINT"),
            openai_api_key=_env("AZURE_OPENAI_API_KEY"),
            openai_embedding_deployment=_env("AZURE_OPENAI_EMBEDDING_DEPLOYMENT"),
            openai_api_version=_env("AZURE_OPENAI_API_VERSION", cls.openai_api_version) or cls.openai_api_version,
            openai_embedding_dimensions=int(dims) if dims else None,
            cohere_endpoint=_env("COHERE_ENDPOINT"),
            cohere_api_key=_env("COHERE_API_KEY"),
            cohere_rerank_path=_env("COHERE_RERANK_PATH", cls.cohere_rerank_path) or cls.cohere_rerank_path,
            cohere_rerank_model=_env("COHERE_RERANK_MODEL", cls.cohere_rerank_model) or cls.cohere_rerank_model,
            cohere_timeout_seconds=float(_env("COHERE_TIMEOUT_SECONDS", "15") or 15),
            graphbuilder_url=_env("GRAPHBUILDER_URL"),
            graphbuilder_token=_env("GRAPHBUILDER_TOKEN"),
            graphbuilder_entra_scope=_env("GRAPHBUILDER_ENTRA_SCOPE"),
        )
