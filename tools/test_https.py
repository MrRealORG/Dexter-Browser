"""Ephemeral loopback HTTPS test. No network access beyond this process's localhost fixture."""
from pathlib import Path
import tempfile,threading,ssl,http.server,subprocess as sp,os,gzip
class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        redirect={"/start":"/page","/downgrade":"http://reader.test/page","/loop":"/loop"}.get(self.path)
        self.send_response(302 if redirect else 200)
        if redirect:self.send_header("Location",redirect)
        body=gzip.compress(b"x"*(3*1024*1024+1) if self.path=="/large" else b"<h1>Live reader test</h1><script>hidden code</script>")
        self.send_header("Content-Type","application/octet-stream" if self.path=="/binary" else "text/html; charset=utf-8")
        self.send_header("Content-Encoding","gzip")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)
with tempfile.TemporaryDirectory() as tmp:
    def openssl(s):
        sp.run(["openssl",*s.split()],cwd=tmp,check=True,stderr=sp.DEVNULL)
    openssl("req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -subj /CN=LocalTestCA -days 1 -addext basicConstraints=critical,CA:TRUE")
    openssl("x509 -in ca.pem -outform DER -out ca.der")
    openssl("req -new -newkey rsa:2048 -nodes -keyout server.key -out req -subj /CN=reader.test")
    Path(tmp,"ext").write_text("subjectAltName=DNS:reader.test\nbasicConstraints=CA:FALSE\n")
    openssl("x509 -req -in req -CA ca.pem -CAkey ca.key -CAcreateserial -days 1 -extfile ext -out server.pem")
    ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(Path(tmp,"server.pem"),Path(tmp,"server.key"))
    with http.server.ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
        server.socket=ctx.wrap_socket(server.socket,server_side=True)
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            sp.run("cargo test --offline --release --locked -p dexter-window local_certificate_and_redirects -- --ignored".split(),check=True,env=dict(os.environ,DEXTER_TEST_CA=str(Path(tmp,"ca.der")),DEXTER_TEST_PORT=str(server.server_port)))
        finally:server.shutdown()
