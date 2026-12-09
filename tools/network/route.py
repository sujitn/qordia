"""A mitmproxy script for `pnpm test:network`: it sends each request for a name in
`QORDIA_TEST_ROUTES` (`name=port,...`) to that port on this computer over HTTP, with the name and
`https` in `X-Forwarded-Host` and `X-Forwarded-Proto`, and refuses the rest. It logs the method,
name and path of each, without the query.
"""

import logging
import os

from mitmproxy import http

ROUTES = {
    name: int(port)
    for name, port in (
        route.split("=", 1) for route in os.environ["QORDIA_TEST_ROUTES"].split(",")
    )
}


def request(flow: http.HTTPFlow) -> None:
    name = flow.request.pretty_host
    port = ROUTES.get(name)
    if port is None:
        flow.response = http.Response.make(502)
        return
    path = flow.request.path.split("?", 1)[0]
    logging.info("inspected %s https://%s%s", flow.request.method, name, path)
    flow.request.headers["X-Forwarded-Host"] = name
    flow.request.headers["X-Forwarded-Proto"] = "https"
    flow.request.scheme = "http"
    flow.request.host = "127.0.0.1"
    flow.request.port = port
