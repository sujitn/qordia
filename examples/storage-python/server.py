"""A sample storage service: the Qordia Storage Protocol v1 (schemas/state-api.yaml) in Python,
with the documents in memory. See README.md."""

import base64
import json
import math
import os
import re
import socket
import sys
import threading
import traceback
import urllib.parse
import urllib.request
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import jwt

# The limits in schemas/state-api.yaml.
KEY_BYTES = 256
DESK_LENGTH = 256
BODY_BYTES = 4 * 1024 * 1024
VALUE_DEPTH = 120
DOCUMENTS_PER_PLACE = 1024
DOCUMENTS_PER_PAGE = 256

SCOPES = {"user", "team"}
KINDS = {"workspace", "state", "settings", "theme"}
ALGORITHMS = ["RS256", "PS256", "ES256"]
# Unicode's control characters (`Cc`).
CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f]")


def setting(name: str) -> str:
    value = os.environ.get(name)
    if not value:
        sys.exit(f"{name} is not set")
    return value


ISSUER = setting("QORDIA_ISSUER")
AUDIENCE = setting("QORDIA_AUDIENCE")
# Where to listen, such as `127.0.0.1:8787` or `[::]:8787`.
HOST, _, PORT = os.environ.get("QORDIA_LISTEN", "127.0.0.1:8787").rpartition(":")
# The documents go when the service stops, so each start names them anew.
SERVICE_ID = str(uuid.uuid4())


class Refusal(Exception):
    """Why a request is refused: its HTTP status and the error code of the protocol."""

    def __init__(self, status: int, code: str, message: str):
        super().__init__(message)
        self.status, self.code, self.message = status, code, message


def invalid(why: str) -> Refusal:
    return Refusal(400, "invalid_input", why)


def stale() -> Refusal:
    return Refusal(412, "conflict", "the document has changed since it was read")


def signing_keys(issuer: str) -> jwt.PyJWKClient:
    """The signing keys of `issuer`, where its discovery document says."""
    url = f"{issuer.rstrip('/')}/.well-known/openid-configuration"
    with urllib.request.urlopen(url, timeout=15) as response:
        discovery = json.load(response)
    jwks_uri = discovery.get("jwks_uri")
    if discovery.get("issuer") != issuer or not isinstance(jwks_uri, str):
        sys.exit(f"{url} is not the discovery document of {issuer}")
    local = urllib.parse.urlsplit(jwks_uri).hostname in ("localhost", "127.0.0.1", "::1")
    if not jwks_uri.startswith("https://") and not local:
        sys.exit(f"the keys of {issuer} are not on HTTPS")
    return jwt.PyJWKClient(jwks_uri, timeout=15)


SIGNING_KEYS = signing_keys(ISSUER)


def user_of(authorization: str | None) -> tuple[str, str]:
    """The user of the access token in `authorization`: its issuer and subject."""
    if authorization is None or not authorization.startswith("Bearer "):
        raise Refusal(401, "unauthenticated", "the request has no access token")
    token = authorization.removeprefix("Bearer ")
    try:
        claims = jwt.decode(
            token,
            SIGNING_KEYS.get_signing_key_from_jwt(token),
            algorithms=ALGORITHMS,
            audience=AUDIENCE,
            issuer=ISSUER,
            leeway=60,
            options={"require": ["iss", "sub", "aud", "exp", "iat"]},
        )
    except jwt.PyJWKClientConnectionError as error:
        raise Refusal(503, "unavailable", "no keys from the sign-in provider") from error
    except jwt.PyJWTError as error:
        raise Refusal(401, "unauthenticated", f"the token cannot be trusted: {error}") from error
    return claims["iss"], claims["sub"]


def text_of(segment: str, what: str) -> str:
    """The text in a segment of the URL: base64url of its UTF-8, without padding."""
    try:
        raw = base64.urlsafe_b64decode(segment + "=" * (-len(segment) % 4))
        # One spelling only, which also refuses other characters, and other bits at the end of the
        # last character, which would decode the same.
        if base64.urlsafe_b64encode(raw).rstrip(b"=").decode() == segment:
            return raw.decode("utf-8")
    except ValueError:
        pass
    raise invalid(f"the URL is malformed: {what} is not base64url")


def desk_of(segment: str) -> str:
    desk = text_of(segment, "the desk")
    if not re.fullmatch("[!-~]+", desk) or len(desk) > DESK_LENGTH:
        raise invalid("the URL is malformed: the desk is no platform id")
    return desk


def key_of(segment: str, what: str = "the key") -> str:
    key = text_of(segment, what)
    # `strip` takes Unicode's white space off, and U+001C to U+001F, which are control characters.
    if key in ("", ".", "..") or key.strip() != key or CONTROL.search(key):
        raise invalid(f"the URL is malformed: {what} is no document key")
    if len(key.encode()) > KEY_BYTES:
        raise invalid(f"the URL is malformed: {what} is too long")
    return key


class Names(dict):
    """An object of a document, which knows whether it had a name twice."""

    def __init__(self, pairs: list[tuple[str, object]]):
        super().__init__(pairs)
        self.twice = len(self) < len(pairs)


def finite(text: str) -> float:
    value = float(text)
    if not math.isfinite(value):
        raise ValueError("a number is too large")
    return value


def integer(text: str) -> int | float:
    finite(text)
    # serde reads `-0` as a float, so it is no integer of 64 bits.
    return -0.0 if text == "-0" else int(text)


def no_constant(text: str) -> None:
    raise ValueError(f"{text} is no JSON")


def depth(value: object) -> int:
    """How many levels of arrays and objects `value` has."""
    deepest = 0
    rest = [(value, 1)]
    while rest:
        part, level = rest.pop()
        if isinstance(part, (dict, list)):
            deepest = max(deepest, level)
            items = part.values() if isinstance(part, dict) else part
            rest.extend((item, level + 1) for item in items)
    return deepest


def readable(body: bytes) -> bytes:
    """`body` if it is a document that every desk can read. Desks read it with serde, which refuses
    more than `json` does: see the limits in schemas/state-api.yaml."""
    try:
        document = json.loads(
            body.decode("utf-8"),
            object_pairs_hook=Names,
            parse_int=integer,
            parse_float=finite,
            parse_constant=no_constant,
        )
        # Python keeps half of a surrogate pair from an escape such as `\ud800`, which UTF-8 cannot
        # encode, in a string or a name.
        json.dumps(document, ensure_ascii=False).encode("utf-8")
    except (ValueError, RecursionError) as error:
        raise invalid(f"the body is no document: {error}") from None
    shaped = isinstance(document, dict) and "value" in document
    revision = document.get("revision") if shaped else None
    if not isinstance(revision, dict) or not isinstance(revision.get("by"), str):
        raise invalid("the body is no document: it needs `revision` and `value`")
    # Only the document and its revision: desks read the value as any JSON.
    if document.twice or revision.twice:
        raise invalid("the body is no document: it has a name twice")
    at = revision.get("at")
    if type(at) is not int or not -(2**63) <= at < 2**63:
        raise invalid("the body is no document: `revision.at` is no integer of 64 bits")
    if depth(document["value"]) > VALUE_DEPTH:
        raise Refusal(413, "limit_exceeded", "the value is too deep")
    return body


class Store:
    """Documents by place and key, in memory. A real service keeps them in its own database, and
    replaces or deletes one only if its ETag is still the one the desk sent (compare-and-swap)."""

    def __init__(self):
        self.lock = threading.Lock()
        self.places: dict[tuple, dict[str, tuple[str, bytes]]] = {}

    def get(self, place: tuple, key: str) -> tuple[str, bytes] | None:
        with self.lock:
            return self.places.get(place, {}).get(key)

    def page(self, place: tuple, after: str | None) -> dict:
        with self.lock:
            documents = self.places.get(place, {})
            # Python orders text by code point, which is the byte order of its UTF-8.
            keys = sorted(key for key in documents if after is None or key > after)
            page = keys[:DOCUMENTS_PER_PAGE]
            found = {"documents": [{"key": key, "etag": documents[key][0]} for key in page]}
        if len(keys) > len(page):
            found["next"] = page[-1]
        return found

    def put(self, place: tuple, key: str, document: bytes, if_match: str | None) -> str:
        """Keeps `document` if the one at `key` has the ETag `if_match`, or if there is none and
        `if_match` is `None`. Returns its ETag."""
        with self.lock:
            documents = self.places.get(place, {})
            if if_match is None and len(documents) >= DOCUMENTS_PER_PLACE:
                raise Refusal(413, "limit_exceeded", "the place has as many documents as it may")
            known = documents[key][0] if key in documents else None
            if known != if_match:
                raise stale()
            # No two versions of a document ever share an ETag, not even after a restart.
            etag = f'"{uuid.uuid4().hex}"'
            documents[key] = (etag, document)
            self.places[place] = documents
            return etag

    def delete(self, place: tuple, key: str, if_match: str) -> None:
        with self.lock:
            documents = self.places.get(place, {})
            if key not in documents or documents[key][0] != if_match:
                raise stale()
            del documents[key]
            if not documents:
                del self.places[place]


STORE = Store()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    # Seconds.
    timeout = 60

    def answer(self) -> None:
        self.consumed = self.started = False
        try:
            user = user_of(self.headers.get("Authorization"))
            self.route(user, self.body())
        except Refusal as refusal:
            if not self.consumed:
                self.discard()
            self.refuse(refusal)
        except Exception:
            self.log_error("a request failed: %s", traceback.format_exc())
            self.close_connection = True
            if not self.started:
                self.refuse(Refusal(503, "unavailable", "the storage service has a problem"))

    # POST and PATCH too, so that they hear 401 or 405, as from the Node server, rather than 501.
    do_GET = do_PUT = do_DELETE = do_POST = do_PATCH = answer

    def length(self) -> int:
        lengths = self.headers.get_all("Content-Length", ["0"])
        framed = len(lengths) == 1 and re.fullmatch("[0-9]{1,15}", lengths[0])
        # http.server reads no chunked body.
        if not framed or "Transfer-Encoding" in self.headers:
            raise invalid("the body needs one Content-Length")
        return int(lengths[0])

    def drain(self, length: int) -> None:
        while length > 0:
            read = len(self.rfile.read(min(length, 1 << 16)))
            length = length - read if read else 0

    def body(self) -> bytes:
        length = self.length()
        self.consumed = True
        if length <= BODY_BYTES:
            return self.rfile.read(length)
        # Read to its end and dropped, so that the client hears why rather than having its
        # connection cut. Only a user with a good token gets this far.
        self.drain(length)
        raise Refusal(413, "limit_exceeded", "the body is too long")

    def discard(self) -> None:
        """Drops the body of a request refused before it was read, so that the connection can carry
        the next one, as a desk whose token has just expired needs. A body that has no one length,
        or that is too long, closes the connection instead, as it would be taken for a request."""
        try:
            length = self.length()
        except Refusal:
            length = None
        if length is None or length > BODY_BYTES:
            self.close_connection = True
        else:
            self.drain(length)

    def route(self, user: tuple[str, str], body: bytes) -> None:
        url = urllib.parse.urlsplit(self.path)
        parts = url.path.split("/")[1:]
        if parts == ["v1", "capabilities"]:
            self.only("GET")
            return self.send_json(200, {"id": SERVICE_ID, "live": False})
        if parts[:1] != ["v1"] or not 3 <= len(parts) <= 5:
            raise Refusal(404, "not_found", "there is no such endpoint")
        desk = desk_of(parts[1])
        if parts[2:] == ["events"]:
            raise Refusal(404, "not_found", "this service has no live updates")
        scope, kind = parts[2], parts[3] if len(parts) > 3 else None
        if scope not in SCOPES or kind not in KINDS:
            raise invalid("there is no such place")
        # Who the user is comes from the token. The team's documents are everyone's.
        place = (desk, None if scope == "team" else user, kind)
        if len(parts) == 4:
            self.only("GET")
            after = urllib.parse.parse_qs(url.query, keep_blank_values=True).get("after")
            page = STORE.page(place, None if after is None else key_of(after[0], "`after`"))
            return self.send_json(200, page)
        self.document(place, scope, key_of(parts[4]), body)

    def document(self, place: tuple, scope: str, key: str, body: bytes) -> None:
        if self.command == "GET":
            found = STORE.get(place, key)
            if found is None:
                raise Refusal(404, "not_found", "there is no such document")
            etag, document = found
            return self.send(200, document, {"ETag": etag})
        if self.command not in ("PUT", "DELETE"):
            raise Refusal(405, "invalid_input", "no such method here")
        if scope == "team":
            raise Refusal(403, "permission_denied", "the team's documents are read-only")
        if_match = self.headers.get("If-Match")
        creates = self.command == "PUT" and self.headers.get("If-None-Match") == "*"
        if if_match is None and not creates:
            why = "the request needs `If-Match` with an ETag, or `If-None-Match: *` to create"
            raise Refusal(428, "invalid_input", why)
        if self.command == "DELETE":
            STORE.delete(place, key, if_match)
            return self.send(204)
        etag = STORE.put(place, key, readable(body), None if creates else if_match)
        self.send(204, None, {"ETag": etag})

    def only(self, method: str) -> None:
        if self.command != method:
            raise Refusal(405, "invalid_input", "no such method here")

    def refuse(self, refusal: Refusal) -> None:
        headers = {"WWW-Authenticate": "Bearer"} if refusal.status == 401 else {}
        self.send_json(refusal.status, {"code": refusal.code, "message": refusal.message}, headers)

    def send_json(self, status: int, payload: object, headers: dict[str, str] | None = None) -> None:
        self.send(status, json.dumps(payload).encode(), headers)

    def send(
        self, status: int, body: bytes | None = None, headers: dict[str, str] | None = None
    ) -> None:
        self.started = True
        self.send_response(status)
        for name, value in (headers or {}).items():
            self.send_header(name, value)
        if self.close_connection:
            self.send_header("Connection", "close")
        if body is not None:
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if body is not None:
            self.wfile.write(body)

    def log_request(self, code: int | str = "-", size: int | str = "-") -> None:
        # Not the path, which has the desks and keys of users.
        print(f"{self.command} {code}", flush=True)


class Server(ThreadingHTTPServer):
    # Desks open several connections at once.
    request_queue_size = 64


if __name__ == "__main__":
    if ":" in HOST:
        Server.address_family = socket.AF_INET6
    with Server((HOST.strip("[]"), int(PORT)), Handler) as server:
        print(f"listening on {HOST}:{PORT}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
