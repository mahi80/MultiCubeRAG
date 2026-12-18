"""Auth headers for Azure services: API key if set, else Entra ID via DefaultAzureCredential
(picks up `az login` locally and managed identity in Azure)."""

from __future__ import annotations

import asyncio
import time
from typing import Protocol

SEARCH_SCOPE = "https://search.azure.com/.default"
COGNITIVE_SCOPE = "https://cognitiveservices.azure.com/.default"


class HeaderProvider(Protocol):
    async def headers(self) -> dict[str, str]: ...


class ApiKeyAuth:
    def __init__(self, key: str, header: str = "api-key") -> None:
        self._key = key
        self._header = header

    async def headers(self) -> dict[str, str]:
        value = f"Bearer {self._key}" if self._header == "Authorization" else self._key
        return {self._header: value}


class EntraAuth:
    """Bearer token for one scope, cached until 5 minutes before expiry."""

    def __init__(self, scope: str, credential=None) -> None:
        self._scope = scope
        self._credential = credential
        self._token: str | None = None
        self._expires_on = 0.0
        self._lock = asyncio.Lock()

    def _get_credential(self):
        if self._credential is None:
            from azure.identity import DefaultAzureCredential

            self._credential = DefaultAzureCredential(exclude_interactive_browser_credential=True)
        return self._credential

    async def headers(self) -> dict[str, str]:
        async with self._lock:
            if self._token is None or time.time() > self._expires_on - 300:
                token = await asyncio.to_thread(self._get_credential().get_token, self._scope)
                self._token, self._expires_on = token.token, float(token.expires_on)
        return {"Authorization": f"Bearer {self._token}"}


class BearerAuth:
    def __init__(self, token: str) -> None:
        self._token = token

    async def headers(self) -> dict[str, str]:
        return {"Authorization": f"Bearer {self._token}"}


def azure_auth(api_key: str | None, scope: str) -> HeaderProvider:
    return ApiKeyAuth(api_key) if api_key else EntraAuth(scope)
