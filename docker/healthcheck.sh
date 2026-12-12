#!/bin/sh
# /healthz sits behind the basic auth (busybox httpd protects by path prefix), so send it.
if [ -n "$WEB_PASSWORD" ]; then
    auth=$(printf '%s:%s' "${WEB_USERNAME:-admin}" "$WEB_PASSWORD" | base64 | tr -d '\n')
    exec wget -q -O /dev/null --header "Authorization: Basic $auth" http://127.0.0.1:8000/healthz
fi
exec wget -q -O /dev/null http://127.0.0.1:8000/healthz
