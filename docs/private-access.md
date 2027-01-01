# Owner-only network boundary

Control Room is a single-user application. Neither an account on a provider, a
LAN address, a successful HTTP request, nor the `Host` header proves a visitor
is the owner. There is deliberately **no application login** and no public
real-data mode. Protect the entire application, including SSE, historical
queries, Data/CSV, health and static routes, not just the map.

## Local (default)

The native binary binds `127.0.0.1:8080` unless configured otherwise. Trust
local users and processes on that machine. A container listens on its internal
address, so `CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1` is an explicit statement
that the operator is supplying another access boundary. It is not a login or
an internet exposure switch. For local-only Docker use, publish on loopback:

```sh
docker run --rm -v control-room-live:/data -p 127.0.0.1:8080:8080 \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 control-room:local
```

Do not publish `0.0.0.0:8080`, open that port on a router, or rely on an arbitrary
LAN's membership as proof of owner identity. A direct client can send `Host:
localhost`. Restrict access to the listener as well as any proxy.

## Example: authenticated owner-only TLS reverse proxy

The checked-in [nginx example](examples/private-proxy.nginx.conf) is one
reference configuration, not a requirement to use nginx or a second app
process. The same protections may be provided by another owner-only gateway or
an authenticated VPN with a restricted listener.

1. Replace the illustrative DNS name `control-room.example.test` in the proxy
   example with the exact dedicated owner-only name, including the permitted
   browser Origin. Use a valid TLS certificate for that name. Provision an
   external password file with one strong unique owner credential; nginx's
   `auth_basic` requires a password hash supported by its `crypt` backend (for
   example `htpasswd -B`, interactive). Protect the private key and password
   file with filesystem permissions readable only by the necessary proxy
   process; do not put them inside the repository or image. Do not send Basic
   authentication over HTTP.
2. Put the backend on a dedicated Docker bridge network; never publish its
   port. The live backend needs outbound HTTPS to reviewed sources, so do not
   put a live backend on a Docker `--internal` network without a separate
   controlled egress path. Host/firewall/routing rules must prevent clients
   from reaching the backend directly, even by its bridge IP. Do not attach
   untrusted containers to that network. For a native backend on the same host,
   keep the loopback binding and proxy to it instead; only trusted local
   processes may have direct access.
3. Connect the TLS proxy to the dedicated backend network and publish **only**
   its TLS port (container port 8443, external 443 in the example). Use the
   published configuration in full, including server-level authentication, Host
   and Origin checks, and stripping client-supplied forwarding and auth headers
   before setting the backend Host. Do not allow unauthenticated health, data,
   asset or upgrade paths through the gateway. Restrict its network access to
   the owner whenever possible, in addition to authentication.

Illustrative deployment commands (use your own locally secured mounts and a
current reviewed nginx image/digest; no credentials on the command line):

```sh
docker network create cr-owner-backend
docker run -d --name control-room --network cr-owner-backend \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 \
  -v control-room-live:/data control-room:local
# The host directory paths below are placeholders; the mount is read-only.
# Certificate/key/password provisioning is intentionally not automated.
docker run -d --name cr-owner-proxy --network cr-owner-backend \
  -p 443:8443 \
  --mount type=bind,source=/path/to/private-proxy-secrets,target=/run/control-room-proxy,readonly \
  --mount type=bind,source=/path/to/private-proxy.nginx.conf,target=/etc/nginx/nginx.conf,readonly \
  --entrypoint nginx nginx:stable-alpine -g 'daemon off;'
```

The backend, reverse proxy and its credentials are the operator's deployment
responsibility. A shipped image or an automated build does not verify a
particular installation. Before admitting real provider data, independently
check from a **non-owner client** that the TLS endpoint challenges/denies it,
that a crafted local-looking Host/Forwarded header cannot get past the boundary,
and that the backend port is unreachable from outside the trusted network.
Check authorized REST/history/Data/CSV/SSE access and logout/access revocation.
The project does not inspect a user's firewall, password store or production
configuration as part of software tests.

## Application guardrails

* Private handlers require a single valid loopback HTTP authority (`localhost`,
  `127.0.0.1`, `[::1]`, optionally with a decimal port). They do not use
  `Forwarded` or `X-Forwarded-*` as identity. Explicit cross-origin Fetch Metadata
  contexts (`cross-site` and `same-site`) are refused, together with opaque or
  malformed Origins. Same-origin browser requests behind a proxy are supported;
  the proxy must check the externally visible Origin. For older browsers without
  Fetch Metadata, the backend accepts a matching loopback Origin, or no Origin;
  the sample proxy validates the external Origin and drops it before forwarding.
  These checks help deter drive-by requests/DNS rebinding. They cannot authenticate
  a non-browser client that chooses its own headers.
* Private API results/errors, SSE and health in the actual executable are sent
  with `Cache-Control: no-store`; no permissive CORS is supplied. The application
  also sets a no-referrer policy, same-origin resource policy, frame-ancestors
  denial and nosniff. Hashed public frontend assets are still immutable/cacheable;
  private response contents are not embedded into those assets. The optional
  online basemap is an explicit browser opt-in, with no cookies, credentials,
  redirects or referrer; requests still reveal the client IP, tile location and
  potentially the browser's CORS Origin. They do not send the historic page URL
  as a Referer.
* The proxy must not add wildcard/credentialed cross-origin headers, cache
  private API responses, buffer SSE for a long time, forward the owner's auth
  credential upstream, or expose a separate unauthenticated listener. Keep
  proxy/access/error logs private. The reference example disables access logs;
  even error logs can contain route/query context. Exported CSV is private data
  and is created in the owner's browser from authorized JSON, not a separate
  public download feature. Do not put that file in a public share.
* Provider credentials are read from runtime environment or ignored `.env`
  files; fixed HTTPS origins/disabled redirects and redacted transport errors
  are enforced by the adapters. Credentials, databases and local map archives
  are excluded from the build context, and must remain outside source trees.
  Container image distribution gives no right to distribute runtime data.
  Only open trusted, operator-produced databases and backup snapshots; do not
  import arbitrary SQLite database/WAL pairs (dependency review tracked in #386).

Automated checks use invented inputs only: `cargo test --locked --test
private_boundary` covers malformed/duplicate local authorities, cross-origin
negatives and response headers. `bash scripts/private-proxy-smoke.sh
control-room:ci` creates an isolated **offline** in-memory backend, a real
nginx TLS proxy with throwaway credentials and certificate, and a separate
untrusted client network. It verifies direct-port isolation, unauthorized and
spoofed requests, authorized REST/history/Data export query/SSE/static files,
private headers and the absence of the invented runtime secrets in responses
and logs. It removes its containers/networks/temporary key when done. The
browser's CSV construction is separately exercised by the `live` browser suite.
This tests the reference boundary, not the operator's installation.
