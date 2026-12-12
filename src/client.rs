//! MQTT-over-WebSocket connection that lives for the whole page and reconnects on its own.

use std::cell::RefCell;
use std::sync::Arc;

use gloo_timers::{callback::Interval, future::TimeoutFuture};
use leptos::prelude::*;
use wasm_bindgen::{prelude::*, JsCast};
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::mqtt::{self, Decoder, Packet};

const KEEP_ALIVE_S: u16 = 30;
const RECONNECT_MS: u32 = 5000;

#[derive(Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Config {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// One received MQTT message, unprocessed.
pub struct RawMsg {
    pub topic: String,
    pub payload: Arc<str>,
    pub timestamp: f64,
}

#[derive(Clone, Copy)]
pub struct Sink {
    pub connected: RwSignal<bool>,
    pub error: RwSignal<Option<String>>,
}

#[derive(Default)]
struct State {
    cfg: Config,
    sink: Option<Sink>,
    ws: Option<WebSocket>,
    ws_opened: bool,
    generation: u32,
    decoder: Decoder,
    connected: bool,
    error: Option<String>,
    topic: Option<String>,
    subscribed: Option<String>,
    next_pkid: u16,
    pending: Vec<RawMsg>,
    ping: Option<Interval>,
    closures: Vec<Closure<dyn FnMut(JsValue)>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn start(cfg: Config, sink: Sink) {
    STATE.with_borrow_mut(|s| s.sink = Some(sink));
    reconfigure(cfg);
}

/// Drops the current connection and connects with new settings.
pub fn reconfigure(cfg: Config) {
    let has_url = !cfg.url.trim().is_empty();
    STATE.with_borrow_mut(|s| {
        s.cfg = cfg;
        s.generation += 1;
        if let Some(old) = s.ws.take() {
            detach(&old);
        }
        s.connected = false;
        s.subscribed = None;
        s.ping = None;
        s.error = (!has_url).then(|| "Keine Broker-URL eingestellt".to_string());
    });
    publish_status();
    if has_url {
        connect();
    }
}

fn detach(ws: &WebSocket) {
    ws.set_onopen(None);
    ws.set_onmessage(None);
    ws.set_onclose(None);
    let _ = ws.close();
}

/// Switches the subscription; applied now if connected, otherwise after the next connect.
pub fn set_topic(topic: Option<String>) {
    STATE.with_borrow_mut(|s| {
        s.topic = topic;
        s.pending.clear();
        sync_subscription(s);
    });
}

/// Messages received since the last call; the UI drains these in batches.
pub fn take_pending() -> Vec<RawMsg> {
    STATE.with_borrow_mut(|s| std::mem::take(&mut s.pending))
}

fn sink() -> Sink {
    STATE.with_borrow(|s| s.sink.expect("client started without sink"))
}

fn publish_status() {
    let (connected, error) = STATE.with_borrow(|s| (s.connected, s.error.clone()));
    let sink = sink();
    sink.connected.set(connected);
    sink.error.set(error);
}

fn connect() {
    let (url, generation) = STATE.with_borrow_mut(|s| {
        s.generation += 1;
        (s.cfg.url.clone(), s.generation)
    });

    let ws = match WebSocket::new_with_str(&url, "mqtt") {
        Ok(ws) => ws,
        Err(e) => {
            STATE.with_borrow_mut(|s| {
                s.error = Some(format!("Ungültige Broker-URL {url}: {}", js_error(&e)))
            });
            publish_status();
            return;
        }
    };
    ws.set_binary_type(BinaryType::Arraybuffer);

    let on_open = Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| handle_open(generation));
    let on_message = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handle_message(generation, ev.unchecked_into())
    });
    let on_close = Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| handle_close(generation));
    ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));

    STATE.with_borrow_mut(|s| {
        if let Some(old) = s.ws.take() {
            detach(&old);
        }
        s.ws = Some(ws);
        s.ws_opened = false;
        // Recomputed when this attempt ends; the UI keeps showing the last one until then.
        s.error = None;
        s.decoder = Decoder::default();
        s.closures = vec![on_open, on_message, on_close];
    });
}

fn schedule_reconnect(generation: u32) {
    leptos::task::spawn_local(async move {
        TimeoutFuture::new(RECONNECT_MS).await;
        // Settings may have changed meanwhile; that already started a new connection.
        if STATE.with_borrow(|s| s.generation == generation) {
            connect();
        }
    });
}

fn send(s: &State, data: &[u8]) {
    if let Some(ws) = &s.ws {
        let _ = ws.send_with_u8_array(data);
    }
}

fn next_pkid(s: &mut State) -> u16 {
    s.next_pkid = s.next_pkid.wrapping_add(1).max(1);
    s.next_pkid
}

fn sync_subscription(s: &mut State) {
    if !s.connected || s.subscribed == s.topic {
        return;
    }
    if let Some(old) = s.subscribed.take() {
        let id = next_pkid(s);
        send(s, &mqtt::unsubscribe(id, &old));
    }
    if let Some(topic) = s.topic.clone() {
        let id = next_pkid(s);
        send(s, &mqtt::subscribe(id, &topic));
        s.subscribed = Some(topic);
    }
}

fn handle_open(generation: u32) {
    STATE.with_borrow_mut(|s| {
        if s.generation != generation {
            return;
        }
        s.ws_opened = true;
        let client_id = format!(
            "loxmqttviewer-{:08x}",
            (js_sys::Math::random() * u32::MAX as f64) as u32
        );
        let user = Some(s.cfg.username.as_str()).filter(|u| !u.is_empty());
        let pass = Some(s.cfg.password.as_str()).filter(|p| !p.is_empty());
        send(s, &mqtt::connect(&client_id, user, pass, KEEP_ALIVE_S));
    });
}

fn handle_message(generation: u32, ev: MessageEvent) {
    let Ok(buf) = ev.data().dyn_into::<js_sys::ArrayBuffer>() else {
        return;
    };
    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
    let mut status_changed = false;

    STATE.with_borrow_mut(|s| {
        if s.generation != generation {
            return;
        }
        let packets = match s.decoder.push(&bytes) {
            Ok(p) => p,
            Err(e) => {
                s.error = Some(e);
                status_changed = true;
                if let Some(ws) = &s.ws {
                    let _ = ws.close();
                }
                return;
            }
        };
        for packet in packets {
            match packet {
                Packet::ConnAck { code: 0 } => {
                    s.connected = true;
                    s.error = None;
                    s.subscribed = None;
                    sync_subscription(s);
                    let ping_ms = KEEP_ALIVE_S as u32 * 1000 * 2 / 3;
                    s.ping = Some(Interval::new(ping_ms, || {
                        STATE.with_borrow(|s| {
                            if s.connected {
                                send(s, &mqtt::pingreq());
                            }
                        })
                    }));
                    status_changed = true;
                }
                Packet::ConnAck { code } => {
                    s.error = Some(format!("Broker: {}", mqtt::connack_error(code)));
                    status_changed = true;
                    if let Some(ws) = &s.ws {
                        let _ = ws.close();
                    }
                }
                Packet::Publish {
                    topic,
                    payload,
                    qos,
                    pkid,
                } => {
                    if qos == 1 {
                        if let Some(id) = pkid {
                            send(s, &mqtt::puback(id));
                        }
                    }
                    s.pending.push(RawMsg {
                        topic,
                        payload: String::from_utf8_lossy(&payload).as_ref().into(),
                        timestamp: js_sys::Date::now(),
                    });
                }
                Packet::SubAck { ok: false } => {
                    s.error = Some("Abonnement vom Broker abgelehnt".into());
                    status_changed = true;
                }
                _ => {}
            }
        }
    });

    if status_changed {
        publish_status();
    }
}

fn handle_close(generation: u32) {
    let current = STATE.with_borrow_mut(|s| {
        if s.generation != generation {
            return false;
        }
        if !s.connected && s.error.is_none() {
            s.error = Some(if s.ws_opened {
                // Some brokers (e.g. NanoMQ) just hang up on bad credentials instead of sending a CONNACK code.
                "Broker hat die Anmeldung abgelehnt – Benutzername/Passwort prüfen".to_string()
            } else {
                format!("Keine Verbindung zu {}", s.cfg.url)
            });
        }
        s.connected = false;
        s.subscribed = None;
        s.ping = None;
        s.ws = None;
        true
    });
    if current {
        publish_status();
        schedule_reconnect(generation);
    }
}

fn js_error(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| {
            e.dyn_ref::<js_sys::Error>()
                .map(|e| String::from(e.message()))
        })
        .unwrap_or_else(|| format!("{e:?}"))
}
