"""Linux CI only. Requires the disposable, disconnected namespace in rust-web.yml."""
from http.client import HTTPSConnection
import json
import socket
import ssl
import subprocess
import unittest

from dashboard import Dashboard, SECRET
from vpn_viewer import ViewerTests


class Network(ViewerTests, Dashboard):
    address = "192.0.2.1"
    https_port = 8443
    viewer_port = 8080

    def listener(self):
        cert, key = self.root / "cert.pem", self.root / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-nodes", "-newkey", "rsa:2048",
                        "-keyout", key, "-out", cert, "-days", "1", "-subj", "/CN=preview",
                        "-addext", f"subjectAltName=IP:{self.address}"], check=True, capture_output=True)
        self.context = ssl.create_default_context(cafile=str(cert))
        return "--https", f"{self.address}:{self.https_port}", cert, key

    def test_host_https(self):
        self.stage_host(reports=True)
        self.host.extend(self.listener())
        with socket.socket() as occupied:
            occupied.bind(("192.0.2.1", 8443))
            occupied.listen()
            self.invoke(*self.host[:-4], "--autostart", *self.host[-4:], expected=1)
            self.assertFalse((self.state / "game/.runtime-owner").exists())
        local = self.launch_host()
        self.assertFalse(self.remote("servers")["servers"])
        self.post(local, "policy", current_password=SECRET, mode="everyone",
                  adapter="vpn0", range="192.0.2.2/32", confirm_sharing=True)
        self.assertFalse(self.remote("servers", source="192.0.2.3")["servers"])
        viewer = self.remote("view").split(";")[0]
        snap = self.remote("snapshot", cookie=viewer)
        self.assertNotIn("worlds", snap)
        for action, operation in [("world", "discover"), ("control", "start")]:
            self.remote(action, cookie=viewer, expected=403, data=dict(
                operation=operation, session_id=snap["session_id"], revision=snap["status"]["revision"]))
        admin = self.remote("login", data={"username": "owner", "password": SECRET}).split(";")[0]
        snap = self.remote("snapshot", cookie=admin)
        self.assertEqual(snap["worlds"]["choices"], ["World.zip"])
        request = dict(session_id=snap["session_id"], revision=snap["status"]["revision"])
        self.remote("control", cookie=admin, expected=403,
                    data=dict(request, session_id="other", operation="start"))
        self.assertIn("catalog", self.remote("world", cookie=admin, data=dict(request, operation="discover")))
        self.post(self.admin(), "policy", mode="private", current_password=SECRET)
        self.remote("world", cookie=admin, expected=403, data=dict(request, operation="discover"))

    def test_admission(self):
        self.imported(*self.listener())
        admin = self.admin()
        rules = dict(current_password=SECRET, mode="everyone", adapter="vpn0",
                     range="192.0.2.2/32", confirm_sharing=True)
        self.assertEqual(self.remote("servers")["servers"], [])
        self.post(admin, "policy", 400, **(rules | {"adapter": "vpn1"}))
        self.post(admin, "policy", **rules)
        self.assertEqual(self.remote("servers", source="192.0.2.3")["servers"], [])
        self.assertEqual([row["id"] for row in self.remote("servers")["servers"]], [self.a])
        self.remote("view", expected=403, instance=self.b)
        cookie = self.remote("view")
        self.assertIn("Secure", cookie)
        session = cookie.split(";")[0]
        self.assertEqual(self.remote("snapshot", cookie=session)["role"], "viewer")
        self.remote("admin", cookie=session, expected=403)
        self.post(self.admin(), "policy", **(rules | {"mode": "admins"}))
        self.remote("snapshot", cookie=session, expected=403)
        self.remote("view", expected=403)
        admin = self.remote("login", data={"username": "owner", "password": SECRET}).split(";")[0]
        self.assertNotIn("interfaces", self.remote("admin", cookie=admin))
        self.remote("policy", data=rules, cookie=admin, expected=403)
        self.post(self.admin(), "policy", mode="private", current_password=SECRET)
        self.remote("snapshot", cookie=admin, expected=403)

    def remote(self, action, source="192.0.2.2", cookie="", instance=None, data=None, expected=200):
        connection = HTTPSConnection("192.0.2.1", 8443, timeout=10, context=self.context,
                                     source_address=(source, 0))
        try:
            headers = {"Origin": "https://192.0.2.1:8443", "Cookie": cookie,
                       "X-Refactored": "1", "Content-Type": "application/json",
                       "X-Forwarded-For": "192.0.2.2"}
            if action == "servers":
                connection.request("GET", "/api/v1/servers", headers=headers)
            else:
                connection.request("POST", f"/api/v1/{instance or self.a}/{action}",
                                   body=json.dumps(data or {}), headers=headers)
            response = connection.getresponse()
            self.assertEqual(response.status, expected)
            return response.getheader("Set-Cookie") or json.loads(response.read())
        finally:
            connection.close()


if __name__ == "__main__":
    unittest.main(defaultTest=["Network.test_admission", "Network.test_host_https",
                               "Network.test_viewer_policy", "Network.test_viewer_browser",
                               "Network.test_viewer_only", "Network.test_viewer_peer_range",
                               "Network.test_share_links"])
