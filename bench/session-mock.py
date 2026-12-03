"""A loopback stand-in for the deco.chat server's auth, for the expired-session checks. Fake tokens only.

mode refuse : every refresh is 400 invalid_grant (the refresh token is dead); everything else 401.
mode down   : the token endpoint is 503 (a server error, not an expired session); everything else 401.
mode relogin: like refuse, plus a working login (register, authorization_code) whose token opens /api/me, /realtime and
              the content API (POST /api/rpc: room.get, room.here, room.command).

Usage (bench/session-expiry.sh runs it): python3 -I bench/session-mock.py <port-file> <log-file> <mode>
"""
import base64, hashlib, json, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs

port_file, log_file, mode = sys.argv[1], sys.argv[2], sys.argv[3]
NEW = "fake-new-access"
lock = threading.Lock()


def log(line):
    with lock, open(log_file, "a") as f:
        f.write(line + "\n")


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def who(self):
        a = self.headers.get("authorization", "")
        return "new" if a == f"Bearer {NEW}" else ("old" if a else "none")

    def send(self, status, body):
        raw = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(raw)))
        self.send_header("connection", "close")
        self.end_headers()
        self.wfile.write(raw)
        self.close_connection = True

    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        body = self.rfile.read(n).decode()
        if self.path == "/oauth/register":
            log("POST /oauth/register")
            return self.send(201, {"client_id": "fake-client-2"})
        if self.path == "/oauth/token":
            grant = parse_qs(body).get("grant_type", [""])[0]
            log(f"POST /oauth/token {grant}")
            if grant == "authorization_code" and mode == "relogin":
                return self.send(200, {"access_token": NEW, "refresh_token": "fake-new-refresh", "expires_in": 3600,
                                       "scope": "person offline_access", "token_type": "bearer"})
            if mode == "down":
                return self.send(503, {"error": "temporarily_unavailable"})
            return self.send(400, {"error": "invalid_grant", "error_description": "Invalid refresh token"})
        if self.path == "/api/rpc":
            # the content API (docs/content-rpc.md): only the calls the app makes, with a room of its own
            try:
                call = json.loads(body)
            except ValueError:
                call = {}
            method = call.get("method", "") if isinstance(call, dict) else ""
            log(f"POST /api/rpc {method} {self.who()}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            if method == "room.get":
                # the room the script cached, as the server would send it
                now = int(time.time() * 1000)
                said = [("bia", "Bom dia! Subi a versão nova do app."), ("ana", "Valeu, vou testar agora."),
                        ("bia", "Me conta se o login segura depois de uma hora.")]
                result = {"t": "state", "me": "ana@example.test", "book": {"title": "Sala de teste", "owner": "ana@example.test"},
                          "messages": [{"id": i + 1, "thread": "main", "author": f"{who}@example.test", "ts": now, "text": text}
                                       for i, (who, text) in enumerate(said)],
                          "epics": [], "members": ["ana@example.test", "bia@example.test"],
                          "names": {"ana@example.test": "Ana Teste", "bia@example.test": "Bia Teste"},
                          "online": ["ana@example.test"], "doc": "# Sala de teste\n\nDe volta, ao vivo."}
            elif method == "room.here":
                result = {"online": ["ana@example.test"]}
            elif method == "room.command":
                result = {"events": []}
            else:
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32601, "message": "method not found"}})
            return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": result})
        log(f"POST {self.path} {self.who()}")
        self.send(401, {"error": "unauthenticated"})

    def do_GET(self):
        who = self.who()
        log(f"GET {self.path} {who}")
        if who != "new":
            return self.send(401, {"error": "unauthenticated"})
        if self.headers.get("upgrade", "").lower() == "websocket":
            key = self.headers["sec-websocket-key"]
            accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            self.wfile.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                              f"Sec-WebSocket-Accept: {accept}\r\n\r\n").encode())
            self.wfile.flush()
            self.connection.settimeout(1)
            end = time.time() + 120  # held open (never longer than the test)
            while time.time() < end:
                try:
                    if not self.connection.recv(4096):
                        break
                except TimeoutError:
                    continue
                except OSError:
                    break
            self.close_connection = True
            return
        if self.path.startswith("/api/me"):
            return self.send(200, {"email": "ana@example.test", "name": "Ana Teste", "books": [], "waits": []})
        self.send(404, {"error": "not found"})


srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
srv.daemon_threads = True
with open(port_file, "w") as f:
    f.write(str(srv.server_address[1]))
srv.serve_forever()
