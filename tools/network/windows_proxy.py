"""A proxy that opens tunnels only for the logged-on Windows user, for `pnpm test:network`.

It offers `Negotiate, NTLM` in one header, as a bank's proxy may, and checks the sign-in through
Windows (SSPI), so the desk signs in as Windows does, with no password of its own. It never logs
who signed in.

    python windows_proxy.py <port>

`QORDIA_TEST_ROUTES` (`name=port,...`) sends each tunnel to a name to that port on this computer,
and others are refused. It prints `listening` when ready, then a line for each tunnel.
"""

import asyncio
import base64
import os
import sys

import spnego

HEAD_BYTES = 16 * 1024
SCHEMES = ("Negotiate", "NTLM")
ROUTES = {
    name: int(port)
    for name, port in (
        route.split("=", 1) for route in os.environ["QORDIA_TEST_ROUTES"].split(",")
    )
}


def answer(status, header=""):
    return f"HTTP/1.1 {status}\r\n{header}Content-Length: 0\r\n\r\n".encode()


def challenge(value):
    return answer("407 Proxy Authentication Required", f"Proxy-Authenticate: {value}\r\n")


async def read_head(reader):
    head = await reader.readuntil(b"\r\n\r\n")
    if len(head) > HEAD_BYTES:
        raise ValueError("the head is too long")
    lines = head.decode("latin-1").split("\r\n")
    method, target, _ = lines[0].split(" ", 2)
    headers = {}
    for line in lines[1:]:
        if ":" in line:
            name, value = line.split(":", 1)
            headers[name.strip().lower()] = value.strip()
    return method, target, headers


async def splice(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
    finally:
        writer.close()


async def serve(reader, writer):
    server = None
    try:
        for _ in range(3):
            method, target, headers = await read_head(reader)
            if method != "CONNECT":
                writer.write(answer("405 Method Not Allowed"))
                return
            scheme, _, given = headers.get("proxy-authorization", "").partition(" ")
            if scheme not in SCHEMES:
                writer.write(challenge(", ".join(SCHEMES)))
                continue
            server = server or spnego.server(protocol=scheme.lower())
            token = server.step(base64.b64decode(given))
            if not server.complete:
                writer.write(challenge(f"{scheme} {base64.b64encode(token).decode()}"))
                continue
            port = ROUTES.get(target.rpartition(":")[0])
            if port is None:
                writer.write(answer("403 Forbidden"))
                print(f"refused a tunnel to {target}", flush=True)
                return
            up_reader, up_writer = await asyncio.open_connection("127.0.0.1", port)
            writer.write(b"HTTP/1.1 200 Connection established\r\n\r\n")
            print(f"tunnel to {target} for a user signed in with {scheme}", flush=True)
            await asyncio.gather(splice(reader, up_writer), splice(up_reader, writer))
            return
        print("refused a tunnel: no sign-in", flush=True)
    except (OSError, ValueError, asyncio.IncompleteReadError, spnego.exceptions.SpnegoError) as error:
        print(f"refused a tunnel: {type(error).__name__}", flush=True)
    finally:
        writer.close()


async def main():
    listening = await asyncio.start_server(serve, "127.0.0.1", int(sys.argv[1]))
    print("listening", flush=True)
    async with listening:
        await listening.serve_forever()


asyncio.run(main())
