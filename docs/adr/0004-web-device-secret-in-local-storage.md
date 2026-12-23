# 0004. The web app keeps the device secret in localStorage

- Status: accepted
- Date: 2026-12-23

## Context

The web app has to stay signed in between visits. It stores the device secret, the invite and the room keys in `localStorage`, and sends them in the body or in headers, the same way the Windows app does. Any script running on the page can read `localStorage`, so one cross-site scripting bug is enough to take over an account. OWASP advises against keeping session identifiers there and recommends `HttpOnly` cookies.

## Decision

Keep the device secret in `localStorage` for v0.4 and close the ways a foreign script could run:

- The server sends a strict content policy: scripts only from its own origin, no inline script or style, no `unsafe-eval`, no framing.
- Text from people, files and webhooks reaches the page only as React elements. `cargo ci` rejects HTML sinks such as `innerHTML` in `web/src` (`WEB-01`) and browser storage outside `store.ts` (`WEB-02`).
- Received files get their type from an allowlist, so SVG and HTML are never rendered.
- The recovery code is never stored. A device can be unlinked from any other one, which also replaces the recovery code.

## Alternatives Considered

- **`HttpOnly` cookie.** A script could not read the secret, but it could still act as the user while the page is open. It needs protection against cross-site requests and a second way to authenticate in every account route, next to the one the Windows app uses.
- **`sessionStorage`.** Same exposure, and the user would have to link the browser again in every new tab.

## Consequences

- The Windows app and the web app use the same account routes.
- A cross-site scripting bug in the web app, or a compromised npm dependency, exposes the account. New dependencies and any change to the content policy need a careful review.
- Each server must have its own origin, because apps on the same origin share `localStorage`.
- Revisit if the web app starts to render HTML from people, loads scripts from another origin, or serves people who do not know each other.
