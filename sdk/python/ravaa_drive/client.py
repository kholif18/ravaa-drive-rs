"""Klien HTTP API Ravaa-Drive — hanya biblioteca standar Python.

Kontrak yang sama dengan SDK TypeScript (`frontend/src/lib/api.ts`)
dan Go (`sdk/go/`): semua respons berbentuk envelope JSON
``{"success": bool, "data": ... | "error": str, "field"?: str}`` dan
kegagalan selalu dilempar sebagai [`RavaDriveError`].

Autentikasi ada dua jalur:

- **Cookie sesi** (default): `login()` menyimpan cookie `token` pada
  cookie jar internal (`http.cookiejar`), sehingga panggilan
  berikutnya otomatis membawa sesi — sama seperti browser.
- **Bearer**: beri `token=` (JWT sesi atau token mobile `ravaa_…`
  dari `mobile_login()`); dikirim sebagai header `Authorization`.
"""

from __future__ import annotations

import json
import urllib.error
import urllib.parse
import urllib.request
from http.cookiejar import CookieJar
from typing import Any, Callable, Optional


class RavaDriveError(Exception):
    """Error API Ravaa-Drive (envelope ``success=false`` atau gagal koneksi).

    `status` adalah kode HTTP (0 bila koneksi gagal total),
    `message` teks `error` server, `field` nama field terkait bila ada
    (mis. ``"password"`` pada gagal login).
    """

    def __init__(
        self, status: int, message: str, field: Optional[str] = None
    ) -> None:
        super().__init__(message)
        self.status = status
        self.message = message
        self.field = field

    def __repr__(self) -> str:  # pragma: no cover - kosmetik
        return (
            f"RavaDriveError(status={self.status!r}, "
            f"message={self.message!r}, field={self.field!r})"
        )


class RavaDriveClient:
    """Klien API Ravaa-Drive.

    Parameter:
        base_url: URL dasar server, mis. ``"http://127.0.0.1:2713"``.
        token: JWT sesi / token mobile untuk header Bearer (opsional).
        opener: opener urllib kustom (untuk test); bila None dibuat
            opener dengan cookie jar internal.
        timeout: timeout per request dalam detik.
    """

    def __init__(
        self,
        base_url: str,
        token: Optional[str] = None,
        opener: Any = None,
        timeout: float = 30,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.token = token
        self.timeout = timeout
        if opener is None:
            jar = CookieJar()
            opener = urllib.request.build_opener(
                urllib.request.HTTPCookieProcessor(jar)
            )
        self._opener = opener

    # ── Inti ──────────────────────────────────────────────────────────

    def _url(self, path: str) -> str:
        if path.startswith(("http://", "https://")):
            return path
        return f"{self.base_url}/{path.lstrip('/')}"

    @staticmethod
    def _error_from(status: int, raw: bytes) -> RavaDriveError:
        message = "Request gagal"
        field = None
        try:
            env = json.loads(raw.decode("utf-8")) if raw else {}
        except (ValueError, UnicodeDecodeError):
            env = {}
        if isinstance(env, dict):
            message = str(env.get("error") or message)
            f = env.get("field")
            field = f if isinstance(f, str) else None
        return RavaDriveError(status, message, field)

    def request(
        self, method: str, path: str, body: Optional[Any] = None
    ) -> dict:
        """Request generik — pintu masuk untuk semua path OpenAPI.

        Mengembalikan envelope sukses apa adanya (biasanya
        ``{"success": True, "data": {...}}``; khusus login berbentuk
        ``{"success": True, "user": {...}}`` — quirk API lama).
        Melempar [`RavaDriveError`] bila `success` false atau HTTP >= 400.
        """
        data: Optional[bytes] = None
        headers = {"Accept": "application/json"}
        if body is not None:
            data = json.dumps(body).encode("utf-8")
            headers["Content-Type"] = "application/json"
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        req = urllib.request.Request(
            self._url(path), data=data, headers=headers, method=method
        )
        try:
            with self._opener.open(req, timeout=self.timeout) as resp:
                raw = resp.read()
                status = getattr(resp, "status", 200)
        except urllib.error.HTTPError as e:
            raw = b""
            if e.fp is not None:
                try:
                    raw = e.read()
                except Exception:
                    raw = b""
            raise self._error_from(e.code, raw) from e
        except urllib.error.URLError as e:
            raise RavaDriveError(0, f"koneksi gagal: {e.reason}") from e

        if not raw:
            return {"success": True}
        try:
            env = json.loads(raw.decode("utf-8"))
        except (ValueError, UnicodeDecodeError) as e:
            raise RavaDriveError(status, "respons bukan JSON") from e
        if not isinstance(env, dict) or not env.get("success", False):
            raise self._error_from(status, raw)
        return env

    def _get(self, path: str) -> dict:
        return self.request("GET", path)

    def _post(self, path: str, body: Any) -> dict:
        return self.request("POST", path, body)

    # ── Auth ──────────────────────────────────────────────────────────

    def health(self) -> dict:
        """`GET /api/health` — liveness publik."""
        return self._get("/api/health")

    def login(self, email: str, password: str) -> dict:
        """`POST /api/auth/login` — sesi lewat cookie (jar internal).

        Respons berbentuk ``{"success": true, "user": {...}}``.
        """
        return self._post("/api/auth/login", {"email": email, "password": password})

    def mobile_login(
        self, email: str, password: str, device_name: Optional[str] = None
    ) -> dict:
        """`POST /api/auth/mobile-login` — respons berisi token `ravaa_…`."""
        body: dict[str, Any] = {"email": email, "password": password}
        if device_name:
            body["deviceName"] = device_name
        return self._post("/api/auth/mobile-login", body)

    def me(self) -> dict:
        """`GET /api/auth/me` — user sesi aktif."""
        return self._get("/api/auth/me")

    def logout(self) -> dict:
        """`POST /api/auth/logout` — hapus cookie sesi."""
        return self._post("/api/auth/logout", {})

    # ── Files ─────────────────────────────────────────────────────────

    def list_files(self, folder_id: Optional[str] = None) -> dict:
        """`GET /api/files?folderId=` — daftar satu folder."""
        path = "/api/files"
        if folder_id:
            path += "?" + urllib.parse.urlencode({"folderId": folder_id})
        return self._get(path)

    def create_folder(self, name: str, parent_id: Optional[str] = None) -> dict:
        """`POST /api/folders` — buat folder `{name, parentId?}`."""
        body: dict[str, Any] = {"name": name}
        if parent_id:
            body["parentId"] = parent_id
        return self._post("/api/folders", body)

    def delete_file(self, file_id: str) -> dict:
        """`DELETE /api/files/{fileId}` — pindah file ke trash."""
        return self.request(
            "DELETE", f"/api/files/{urllib.parse.quote(file_id, safe='')}"
        )

    def search(self, q: str) -> dict:
        """`GET /api/search?q=` — cari file/folder (query < 2 char diabaikan server)."""
        return self._get("/api/search?" + urllib.parse.urlencode({"q": q}))

    # ── Notes / Todos / Contacts ──────────────────────────────────────

    def list_notes(self) -> dict:
        """`GET /api/notes` — daftar catatan sesi."""
        return self._get("/api/notes")

    def create_note(
        self,
        title: str,
        content: str = "",
        notebook_id: Optional[str] = None,
        tags: Any = None,
    ) -> dict:
        """`POST /api/notes` — body mengikuti UI web (`tags` string, list digabung koma)."""
        if isinstance(tags, (list, tuple)):
            tags = ",".join(str(t) for t in tags)
        return self._post(
            "/api/notes",
            {
                "title": title,
                "content": content,
                "notebookId": notebook_id,
                "tags": tags,
            },
        )

    def list_todo_lists(self) -> dict:
        """`GET /api/todo-lists`."""
        return self._get("/api/todo-lists")

    def create_todo_list(self, name: str) -> dict:
        """`POST /api/todo-lists` `{name}`."""
        return self._post("/api/todo-lists", {"name": name})

    def list_todos(self, list_id: Optional[str] = None) -> dict:
        """`GET /api/todos?listId=`."""
        path = "/api/todos"
        if list_id:
            path += "?" + urllib.parse.urlencode({"listId": list_id})
        return self._get(path)

    def create_todo(
        self,
        title: str,
        priority: str = "MEDIUM",
        due_date: Optional[str] = None,
        list_id: Optional[str] = None,
    ) -> dict:
        """`POST /api/todos` — body mengikuti UI web."""
        return self._post(
            "/api/todos",
            {
                "title": title,
                "priority": priority,
                "dueDate": due_date,
                "listId": list_id,
            },
        )

    def list_contacts(self) -> dict:
        """`GET /api/contacts`."""
        return self._get("/api/contacts")

    def create_contact(self, payload: dict) -> dict:
        """`POST /api/contacts` — payload diteruskan apa adanya (displayName, email, …)."""
        return self._post("/api/contacts", payload)

    # ── Vault ─────────────────────────────────────────────────────────

    def vault_key_package(self) -> dict:
        """`GET /api/vault/key-package` — bahan buka kunci vault sesi."""
        return self._get("/api/vault/key-package")

    def list_vault_files(self) -> dict:
        """`GET /api/vault/files` — metadata terenkripsi milik sesi."""
        return self._get("/api/vault/files")
