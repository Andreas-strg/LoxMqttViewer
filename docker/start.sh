#!/bin/sh
# Writes the runtime config for the app and the optional basic auth from env vars,
# then serves /www with busybox httpd.
set -e

json_escape() {
    printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}

cat > /www/config.json <<EOF
{"url":"$(json_escape "$MQTT_URL")","username":"$(json_escape "$MQTT_USERNAME")","password":"$(json_escape "$MQTT_PASSWORD")"}
EOF
echo ok > /www/healthz

{
    echo '.html:text/html; charset=utf-8'
    echo '.json:application/json'
    if [ -n "$WEB_PASSWORD" ]; then
        echo "/:${WEB_USERNAME:-admin}:$(httpd -m "$WEB_PASSWORD")"
    fi
} > /tmp/httpd.conf

echo "LoxMqttViewer: listening on :8000 (basic auth: $([ -n "$WEB_PASSWORD" ] && echo on || echo off))"
exec httpd -f -p 8000 -h /www -c /tmp/httpd.conf -r LoxMqttViewer
