"""Unit test SDK Python — opener palsu, tanpa jaringan sungguhan.

Jalankan dari folder `sdk/python`: `python3 -m unittest discover -s tests -v`
"""

import io
import json
import unittest
import urllib.error
import urllib.parse

from ravaa_drive import RavaDriveClient, RavaDriveError


class FakeResponse:
    def __init__(self, body, status=200):
        self._body = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.status = status

    def read(self):
        return self._body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


class FakeOpener:
    """Merekam request terakhir dan menjalankan handler yang diberikan."""

    def __init__(self, handler):
        self.handler = handler
        self.requests = []

    def open(self, req, timeout=None):
        self.requests.append(req)
        return self.handler(req)


def make_client(handler, **kw):
    opener = FakeOpener(handler)
    client = RavaDriveClient("http://contoh.test/", opener=opener, **kw)
    return client, opener


def headers_of(req):
    return {k.lower(): v for k, v in req.headers.items()}


class TestRequest(unittest.TestCase):
    def test_health_menggabungkan_url(self):
        client, opener = make_client(lambda req: FakeResponse({"success": True, "data": {"status": "ok"}}))
        out = client.health()
        self.assertEqual(out["data"]["status"], "ok")
        self.assertEqual(opener.requests[0].full_url, "http://contoh.test/api/health")
        self.assertEqual(opener.requests[0].get_method(), "GET")

    def test_login_mengirim_kredensial_json(self):
        client, opener = make_client(lambda req: FakeResponse({"success": True, "user": {"id": "u1", "role": "admin"}}))
        out = client.login("a@b.c", "rahasia")
        self.assertEqual(out["user"]["id"], "u1")
        req = opener.requests[0]
        self.assertEqual(req.full_url, "http://contoh.test/api/auth/login")
        self.assertEqual(req.get_method(), "POST")
        self.assertIn("application/json", headers_of(req)["content-type"])
        self.assertEqual(
            json.loads(req.data.decode()),
            {"email": "a@b.c", "password": "rahasia"},
        )

    def test_bearer_dikirim_bila_token_diisi(self):
        client, opener = make_client(lambda req: FakeResponse({"success": True}), token="ravaa_abc")
        client.me()
        self.assertEqual(headers_of(opener.requests[0])["authorization"], "Bearer ravaa_abc")

    def test_error_http_menjadi_exception_berenvelope(self):
        def handler(req):
            body = json.dumps({"success": False, "error": "Email sudah digunakan"}).encode()
            raise urllib.error.HTTPError(req.full_url, 409, "Conflict", {}, io.BytesIO(body))

        client, _ = make_client(handler)
        with self.assertRaises(RavaDriveError) as cm:
            client.request("POST", "/api/admin/users", {})
        self.assertEqual(cm.exception.status, 409)
        self.assertEqual(cm.exception.message, "Email sudah digunakan")

    def test_field_error_terbawa(self):
        def handler(req):
            body = json.dumps({"success": False, "error": "Password salah", "field": "password"}).encode()
            raise urllib.error.HTTPError(req.full_url, 401, "Unauthorized", {}, io.BytesIO(body))

        client, _ = make_client(handler)
        with self.assertRaises(RavaDriveError) as cm:
            client.login("a@b.c", "salah")
        self.assertEqual(cm.exception.field, "password")

    def test_success_false_pada_http_200_tetap_error(self):
        client, _ = make_client(lambda req: FakeResponse({"success": False, "error": "aneh"}, status=200))
        with self.assertRaises(RavaDriveError):
            client.me()

    def test_url_error_menjadi_status_0(self):
        def handler(req):
            raise urllib.error.URLError("koneksi ditolak")

        client, _ = make_client(handler)
        with self.assertRaises(RavaDriveError) as cm:
            client.health()
        self.assertEqual(cm.exception.status, 0)


class TestConvenience(unittest.TestCase):
    def test_list_files_mengode_folder_id(self):
        client, opener = make_client(lambda req: FakeResponse({"success": True, "data": {"files": []}}))
        client.list_files("root folder")
        q = urllib.parse.parse_qs(urllib.parse.urlparse(opener.requests[0].full_url).query)
        self.assertEqual(q, {"folderId": ["root folder"]})

    def test_create_folder_melewatkan_parent_kosong(self):
        seen = []

        def handler(req):
            seen.append(json.loads(req.data.decode()))
            return FakeResponse({"success": True})

        client, _ = make_client(handler)
        client.create_folder("Baru")
        client.create_folder("Anak", parent_id="f1")
        self.assertEqual(seen[0], {"name": "Baru"})
        self.assertEqual(seen[1], {"name": "Anak", "parentId": "f1"})

    def test_search_mengode_query(self):
        client, opener = make_client(lambda req: FakeResponse({"success": True}))
        client.search("laporan akhir")
        q = urllib.parse.parse_qs(urllib.parse.urlparse(opener.requests[0].full_url).query)
        self.assertEqual(q, {"q": ["laporan akhir"]})

    def test_opener_default_terbangun_tanpa_jaringan(self):
        client = RavaDriveClient("http://127.0.0.1:2713")
        self.assertIsNotNone(client._opener)


if __name__ == "__main__":
    unittest.main()
