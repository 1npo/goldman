"""The local Link web app: link new Items, repair them in update mode, remove them.

It listens on 127.0.0.1 only and trusts nothing else about the network:

- Every request's `Host` must be `127.0.0.1:<port>`, `localhost:<port>`, or the host
  of `plaid.redirect_uri`, which defeats DNS rebinding.
- The page needs the per-run session key, from the printed URL (`?k=`) or the
  HttpOnly cookie the first visit sets. Every `/api/*` call must send it in the
  `X-Goldman-Key` header; a custom header also forces a CORS preflight, which this
  app never answers, so other sites cannot call the API.
- Access tokens never appear in a page, a response, or a log line. If `token.json`
  cannot be written after an exchange, the token is printed once to the terminal
  that runs `goldman link`, so the Item is not lost.
"""

import hmac
import logging
import secrets
import sys
from typing import Any, TextIO
from urllib.parse import urlsplit

from flask import Flask, Response, jsonify, render_template, request

from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app.config import Config
from goldman.app.link.service import LinkError, LinkService, PendingLink
from goldman.core.clock import Clock
from goldman.core.errors import GoldmanError
from goldman.core.ports import PlaidGateway
from goldman.core.secrets import Secret

log = logging.getLogger(__name__)

COOKIE = 'goldman_link'
KEY_HEADER = 'X-Goldman-Key'
PLAID_SCRIPT = 'https://cdn.plaid.com/link/v2/stable/link-initialize.js'


def _body() -> dict[str, Any]:
    data = request.get_json(silent=True)
    if not isinstance(data, dict):
        raise LinkError(400, 'BAD_REQUEST', 'The request body must be a JSON object')
    return data


def _string(data: dict[str, Any], key: str) -> str:
    value = data.get(key)
    if not isinstance(value, str) or not value:
        raise LinkError(400, 'BAD_REQUEST', f'{key} must be a non-empty string')
    return value


def _optional_string(data: dict[str, Any], key: str) -> str | None:
    return None if data.get(key) is None else _string(data, key)


def _object(data: dict[str, Any], key: str) -> dict[str, Any]:
    value = data.get(key, {})
    if not isinstance(value, dict):
        raise LinkError(400, 'BAD_REQUEST', f'{key} must be an object')
    return value


def _string_list(data: dict[str, Any], key: str) -> list[str]:
    value = data.get(key, [])
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise LinkError(400, 'BAD_REQUEST', f'{key} must be a list of strings')
    return value


def allowed_hosts(port: int, redirect_uri: str) -> frozenset[str]:
    hosts = {f'127.0.0.1:{port}', f'localhost:{port}'}
    if redirect_uri:
        hosts.add(urlsplit(redirect_uri).netloc.lower())
    return frozenset(hosts)


def _item_view(entry: TokenEntry) -> dict[str, Any]:
    """What the page may know about an Item: everything except the access token."""
    return {
        'item_id': entry.item_id,
        'institution_id': entry.institution_id,
        'institution_name': entry.institution_name or 'Unknown institution',
        'accounts': [
            {'name': a.name or a.official_name or a.account_id, 'mask': a.mask}
            for a in entry.accounts
        ],
        'linked': entry.linked_at.date().isoformat() if entry.linked_at else None,
    }


def create_app(
    gateway: PlaidGateway,
    store: TokenStore,
    config: Config,
    clock: Clock,
    *,
    session_key: str | None = None,
    terminal: TextIO | None = None,
) -> Flask:
    """The Link app. `session_key` defaults to a fresh random key per run."""
    key = session_key or secrets.token_urlsafe(16)
    Secret(key)  # registers it, so log redaction hides it in request lines
    environment = config.plaid.environment
    hosts = allowed_hosts(config.link.port, config.plaid.redirect_uri)
    service = LinkService(gateway, store, environment, clock, terminal or sys.stdout)

    app = Flask(__name__)
    app.config['SESSION_KEY'] = key
    app.extensions['goldman_link'] = service

    def key_matches(value: str | None) -> bool:
        return value is not None and hmac.compare_digest(value.encode(), key.encode())

    @app.errorhandler(LinkError)
    def api_error(e: LinkError):
        return jsonify({'error': {'code': e.code, 'message': e.message}}), e.status

    @app.errorhandler(GoldmanError)
    def goldman_error(e: GoldmanError):
        log.error('%s', e)
        return jsonify({'error': {'code': 'ERROR', 'message': str(e)}}), 500

    @app.before_request
    def check_request():
        if request.host.lower() not in hosts:
            log.warning('Refused request for host %r', request.host)
            raise LinkError(
                403,
                'FORBIDDEN',
                f'Wrong host. Open http://127.0.0.1:{config.link.port}/ (the tunnel must '
                'use the same port).',
            )
        if request.path.startswith('/api/'):
            if not key_matches(request.headers.get(KEY_HEADER)):
                raise LinkError(403, 'FORBIDDEN', 'Missing or wrong session key')
        elif not (
            key_matches(request.args.get('k')) or key_matches(request.cookies.get(COOKIE))
        ):
            raise LinkError(
                403,
                'FORBIDDEN',
                'Open the URL that goldman link printed (it has ?k=...).',
            )

    @app.after_request
    def harden(response: Response) -> Response:
        response.headers['Referrer-Policy'] = 'no-referrer'
        response.headers['Cache-Control'] = 'no-store'
        response.headers['X-Frame-Options'] = 'DENY'
        response.headers['X-Content-Type-Options'] = 'nosniff'
        return response

    def page(mode: str, pending: PendingLink | None = None) -> Response:
        html = render_template(
            'link.html',
            mode=mode,
            environment=environment,
            session_key=key,
            items=[_item_view(e) for e in service.entries()],
            pending=(
                {'link_token': pending.link_token, 'item_id': pending.item_id}
                if pending
                else None
            ),
            plaid_script=PLAID_SCRIPT,
        )
        response = Response(html, mimetype='text/html')
        response.set_cookie(COOKIE, key, httponly=True, samesite='Lax', path='/')
        return response

    @app.get('/')
    def index():
        return page('main')

    @app.get('/oauth-return')
    def oauth_return():
        if service.pending is None:
            raise LinkError(
                409,
                'NO_PENDING_LINK',
                'No Link session is waiting for this OAuth redirect. Start again from '
                'the main page.',
            )
        return page('oauth', service.pending)

    @app.post('/api/link_token')
    def api_link_token():
        item_id = _optional_string(_body(), 'item_id')
        return jsonify({'link_token': service.link_token(item_id)})

    @app.post('/api/duplicates')
    def api_duplicates():
        found = service.duplicates(_object(_body(), 'metadata'))
        return jsonify(
            {
                'duplicates': [
                    {'item_id': e.item_id, 'institution_name': e.institution_name}
                    for e in found
                ]
            }
        )

    @app.post('/api/exchange')
    def api_exchange():
        data = _body()
        public_token = _string(data, 'public_token')
        metadata = _object(data, 'metadata')
        replaces = _string_list(data, 'replaces')
        return jsonify(service.exchange(public_token, metadata, replaces))

    @app.post('/api/update_done')
    def api_update_done():
        item_id = _string(_body(), 'item_id')
        return jsonify({'item_id': item_id, 'warnings': service.update_done(item_id)})

    @app.post('/api/remove')
    def api_remove():
        item_id = _string(_body(), 'item_id')
        service.remove(item_id)
        return jsonify({'item_id': item_id})

    @app.post('/api/status')
    def api_status():
        return jsonify({'items': service.status()})

    return app
