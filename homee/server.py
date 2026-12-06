#!/usr/bin/env python3
"""Homee server: static app + data + thin proxies to local AI (Qwen4 via llama.cpp, Speaches TTS/STT).

Standard library only. Config via env:
  WWW_DIR   static frontend (default /app/www)
  DATA_DIR  exported property data + config.json + leads (default /data)
  LLM_URL   OpenAI-compatible base, e.g. https://xxxx.anduslim.olares.com/v1
  LLM_MODEL model id (default Qwen4-35B-A3B)
  SPEECH_URL Speaches base, e.g. https://yyyy.anduslim.olares.com/v1
  TTS_MODEL / TTS_VOICE (default speaches-ai/Kokoro-82M-v1.0-ONNX / af_heart)
  STT_MODEL (default Systran/faster-whisper-small)
  PORT (default 8080)
"""
import gzip
import json
import os
import re
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

WWW = os.environ.get("WWW_DIR", "/app/www")
DATA = os.environ.get("DATA_DIR", "/data")
LLM_URL = os.environ.get("LLM_URL", "").rstrip("/")
LLM_MODEL = os.environ.get("LLM_MODEL", "Qwen4-35B-A3B")
SPEECH_URL = os.environ.get("SPEECH_URL", "").rstrip("/")
TTS_MODEL = os.environ.get("TTS_MODEL", "speaches-ai/Kokoro-82M-v1.0-ONNX")
TTS_VOICE = os.environ.get("TTS_VOICE", "af_heart")
STT_MODEL = os.environ.get("STT_MODEL", "Systran/faster-whisper-small")
PORT = int(os.environ.get("PORT", "8080"))

TYPES = {
    ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8", ".json": "application/json",
    ".geojson": "application/json", ".png": "image/png", ".jpg": "image/jpeg",
    ".svg": "image/svg+xml", ".webp": "image/webp", ".mp4": "video/mp4",
    ".ico": "image/x-icon",
}
_gz_cache = {}
_gz_lock = threading.Lock()
_lead_lock = threading.Lock()
MAX_BODY = 8 * 1024 * 1024


def gz_bytes(path):
    st = os.stat(path)
    key = (path, st.st_mtime, st.st_size)
    with _gz_lock:
        hit = _gz_cache.get(path)
        if hit and hit[0] == key:
            return hit[1]
    with open(path, "rb") as f:
        data = gzip.compress(f.read(), 6)
    with _gz_lock:
        _gz_cache[path] = (key, data)
    return data


class H(BaseHTTPRequestHandler):
    server_version = "Homee/1.0"
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        if not self.path.startswith("/data/"):
            super().log_message(fmt, *args)

    # ---------- helpers
    def _send(self, code, body, ctype="application/json", extra=None):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        elif isinstance(body, str):
            body = body.encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def _body(self):
        n = int(self.headers.get("Content-Length") or 0)
        if n > MAX_BODY:
            raise ValueError("body too large")
        return self.rfile.read(n) if n else b""

    def _file(self, root, rel):
        rel = rel.split("?", 1)[0]
        path = os.path.realpath(os.path.join(root, rel.lstrip("/")))
        if not path.startswith(os.path.realpath(root) + os.sep) or not os.path.isfile(path):
            return self._send(404, {"error": "not found"})
        ext = os.path.splitext(path)[1].lower()
        ctype = TYPES.get(ext, "application/octet-stream")
        cache = "no-cache" if ext in (".html", ".json", ".geojson") else "public, max-age=3600"
        if ext in (".html", ".js", ".css", ".json", ".geojson", ".svg") and "gzip" in (self.headers.get("Accept-Encoding") or ""):
            body = gz_bytes(path)
            return self._send(200, body, ctype, {"Content-Encoding": "gzip", "Cache-Control": cache, "Vary": "Accept-Encoding"})
        with open(path, "rb") as f:
            body = f.read()
        self._send(200, body, ctype, {"Cache-Control": cache})

    def _upstream(self, url, data, headers, timeout=120):
        req = urllib.request.Request(url, data=data, headers=headers, method="POST")
        return urllib.request.urlopen(req, timeout=timeout)

    # ---------- routes
    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        p = self.path.split("?", 1)[0]
        if p == "/healthz":
            return self._send(200, {"ok": True})
        if p == "/api/status":
            return self._send(200, {"llm": bool(LLM_URL), "speech": bool(SPEECH_URL), "model": LLM_MODEL})
        if p == "/api/config":
            cfg = {}
            try:
                with open(os.path.join(DATA, "config.json")) as f:
                    cfg = json.load(f)
            except Exception:
                pass
            return self._send(200, cfg)
        if p.startswith("/data/"):
            if os.path.basename(p).startswith(("leads", "config")):
                return self._send(404, {"error": "not found"})
            return self._file(DATA, p[len("/data/"):])
        if p in ("/", ""):
            p = "/index.html"
        return self._file(WWW, p)

    def do_POST(self):
        p = self.path.split("?", 1)[0]
        try:
            if p == "/api/chat":
                return self.chat()
            if p == "/api/tts":
                return self.tts()
            if p == "/api/stt":
                return self.stt()
            if p == "/api/lead":
                return self.lead()
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            return self._send(502, {"error": "upstream unavailable", "detail": str(e)[:200]})
        except ValueError as e:
            return self._send(400, {"error": str(e)[:200]})
        self._send(404, {"error": "not found"})

    def chat(self):
        if not LLM_URL:
            return self._send(503, {"error": "llm not configured"})
        req = json.loads(self._body() or b"{}")
        msgs = req.get("messages") or []
        if not isinstance(msgs, list) or len(json.dumps(msgs)) > 200_000:
            raise ValueError("bad messages")
        payload = {
            "model": LLM_MODEL, "messages": msgs, "stream": True,
            "temperature": float(req.get("temperature", 0.4)),
            "max_tokens": min(int(req.get("max_tokens", 600)), 1500),
            "chat_template_kwargs": {"enable_thinking": False},
        }
        up = self._upstream(LLM_URL + "/chat/completions", json.dumps(payload).encode(),
                            {"Content-Type": "application/json", "Accept": "text/event-stream"}, timeout=180)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        try:
            while True:
                chunk = up.read1(4096) if hasattr(up, "read1") else up.read(4096)
                if not chunk:
                    break
                self.wfile.write(b"%x\r\n%s\r\n" % (len(chunk), chunk))
                self.wfile.flush()
        finally:
            up.close()
            self.wfile.write(b"0\r\n\r\n")

    def tts(self):
        if not SPEECH_URL:
            return self._send(503, {"error": "speech not configured"})
        req = json.loads(self._body() or b"{}")
        text = str(req.get("text", ""))[:1200].strip()
        if not text:
            raise ValueError("empty text")
        payload = {"model": TTS_MODEL, "voice": req.get("voice") or TTS_VOICE, "input": text,
                   "response_format": "mp3", "speed": float(req.get("speed", 1.0))}
        up = self._upstream(SPEECH_URL + "/audio/speech", json.dumps(payload).encode(),
                            {"Content-Type": "application/json"}, timeout=60)
        body = up.read()
        self._send(200, body, "audio/mpeg", {"Cache-Control": "no-store"})

    def stt(self):
        if not SPEECH_URL:
            return self._send(503, {"error": "speech not configured"})
        audio = self._body()
        if not audio:
            raise ValueError("no audio")
        ctype = self.headers.get("Content-Type", "audio/webm").split(";")[0]
        ext = {"audio/webm": "webm", "audio/ogg": "ogg", "audio/mp4": "m4a", "audio/wav": "wav", "audio/mpeg": "mp3"}.get(ctype, "webm")
        boundary = "----homee%d" % int(time.time() * 1000)
        parts = []
        for k, v in (("model", STT_MODEL), ("language", "en"), ("response_format", "json")):
            parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode())
        parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="speech.{ext}"\r\nContent-Type: {ctype}\r\n\r\n'.encode() + audio + b"\r\n")
        parts.append(f"--{boundary}--\r\n".encode())
        up = self._upstream(SPEECH_URL + "/audio/transcriptions", b"".join(parts),
                            {"Content-Type": f"multipart/form-data; boundary={boundary}"}, timeout=60)
        self._send(200, up.read())

    def lead(self):
        req = json.loads(self._body() or b"{}")
        if not isinstance(req, dict):
            raise ValueError("bad lead")
        phone = re.sub(r"[^\d+]", "", str(req.get("phone", "")))[:20]
        if len(re.sub(r"\D", "", phone)) < 8 or not req.get("consent"):
            raise ValueError("phone and consent required")
        rec = {"ts": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "phone": phone,
               "name": str(req.get("name", ""))[:80], "profile": req.get("profile"),
               "plan": req.get("plan"), "shortlist": (req.get("shortlist") or [])[:30],
               "source": str(req.get("source", "plan"))[:20], "reason": str(req.get("reason", ""))[:20],
               "prefs": req.get("prefs") if isinstance(req.get("prefs"), dict) else None,
               "watch": [str(x)[:120] for x in (req.get("watch") or [])[:50]] if isinstance(req.get("watch"), list) else [],
               "filters": str(req.get("filters", ""))[:2000]}
        rec = {k: v for k, v in rec.items() if v not in (None, "", [])}
        line = json.dumps(rec, ensure_ascii=False)
        if len(line) > 50_000:
            raise ValueError("lead too large")
        with _lead_lock, open(os.path.join(DATA, "leads.jsonl"), "a") as f:
            f.write(line + "\n")
        self._send(200, {"ok": True})


if __name__ == "__main__":
    print(f"Homee on :{PORT} www={WWW} data={DATA} llm={'on' if LLM_URL else 'off'} speech={'on' if SPEECH_URL else 'off'}", flush=True)
    ThreadingHTTPServer(("0.0.0.0", PORT), H).serve_forever()
