"""Host and Origin guard against DNS rebinding and cross-site requests."""

from __future__ import annotations

import pytest
from fastapi.testclient import TestClient

from infamous_audio.ui import app as ui_app
from infamous_audio.ui.guard import host_name, is_allowed_host


@pytest.fixture
def client() -> TestClient:
    return TestClient(ui_app.app, follow_redirects=False)


class TestHost:
    @pytest.mark.parametrize(
        "host",
        ["localhost:8000", "127.0.0.1:8000", "[::1]:8000", "[::1]", "::1", "192.168.1.5:80"],
    )
    def test_loopback_and_ip_literals_allowed(self, client: TestClient, host: str) -> None:
        assert client.get("/", headers={"Host": host}).status_code == 200

    @pytest.mark.parametrize("host", ["evil.example", "evil.example:8000", "localhost.evil.com"])
    def test_foreign_hostname_rejected(self, client: TestClient, host: str) -> None:
        resp = client.get("/", headers={"Host": host})
        assert resp.status_code == 400
        assert resp.headers["content-type"].startswith("text/plain")

    def test_extra_allowed_host(self, client: TestClient, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr(ui_app.app.state, "allowed_hosts", {"studio.lan"})
        assert client.get("/", headers={"Host": "studio.lan:8000"}).status_code == 200
        assert client.get("/", headers={"Host": "other.lan"}).status_code == 400

    def test_host_name_parsing(self) -> None:
        assert host_name("LocalHost:8000") == "localhost"
        assert host_name("[::1]:8000") == "::1"
        assert not is_allowed_host("", frozenset())


class TestOrigin:
    def test_foreign_origin_post_rejected(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new", data={"name": "x"}, headers={"Origin": "http://evil.example"}
        )
        assert resp.status_code == 403

    def test_null_origin_rejected(self, client: TestClient) -> None:
        assert (
            client.post("/projects/new", data={"name": "x"}, headers={"Origin": "null"}).status_code
            == 403
        )

    def test_other_port_origin_rejected(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new",
            data={"name": "x"},
            headers={"Host": "localhost:8000", "Origin": "http://localhost:9999"},
        )
        assert resp.status_code == 403

    def test_same_origin_post_allowed(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new",
            data={"name": "bad/name"},
            headers={"Host": "localhost:8000", "Origin": "http://localhost:8000"},
        )
        assert resp.status_code == 303

    def test_missing_origin_allowed(self, client: TestClient) -> None:
        assert client.post("/projects/new", data={"name": "bad/name"}).status_code == 303

    def test_sec_fetch_site_cross_site_rejected(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new", data={"name": "x"}, headers={"Sec-Fetch-Site": "cross-site"}
        )
        assert resp.status_code == 403

    def test_sec_fetch_site_same_origin_allowed(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new", data={"name": "bad/name"}, headers={"Sec-Fetch-Site": "same-origin"}
        )
        assert resp.status_code == 303

    def test_get_with_foreign_origin_allowed(self, client: TestClient) -> None:
        assert client.get("/", headers={"Origin": "http://evil.example"}).status_code == 200

    def test_ipv6_loopback_same_origin_post(self, client: TestClient) -> None:
        resp = client.post(
            "/projects/new",
            data={"name": "bad/name"},
            headers={"Host": "[::1]:8000", "Origin": "http://[::1]:8000"},
        )
        assert resp.status_code == 303
