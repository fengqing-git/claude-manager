"""The same kind of server over HTTP, with one tool; `heard` has each message and its Authorization."""
import http.server
import json
import threading


class Web:
    def __init__(self):
        self.heard = heard = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                self.send_response(405)
                self.end_headers()

            def do_DELETE(self):
                self.send_response(200)
                self.end_headers()

            def do_POST(self):
                message = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                heard.append({"auth": self.headers.get("Authorization"), "message": message})
                if "id" not in message:
                    self.send_response(202)
                    self.end_headers()
                    return
                data = json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": answer(message)}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{server.server_port}/mcp"


def answer(message):
    params = message.get("params") or {}
    if message["method"] == "initialize":
        return {"protocolVersion": params["protocolVersion"], "capabilities": {"tools": {}},
                "serverInfo": {"name": "bed", "version": "1"}}
    if message["method"] == "tools/list":
        schema = {"type": "object", "properties": {"text": {"type": "string"}}}
        return {"tools": [{"name": "echo", "description": "Bed echo", "inputSchema": schema}]}
    if message["method"] == "tools/call":
        return {"content": [{"type": "text", "text": f"web heard {json.dumps(params.get('arguments'))}"}]}
    return {}
