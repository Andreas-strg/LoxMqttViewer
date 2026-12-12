use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gloo_timers::callback::{Interval, Timeout};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::client::{self, Config, Sink};
use crate::flatten::flatten_message;
use crate::tree::{self, Line, TreeItem};

/// Rows fade smoothly from green to neutral over this time (keep in sync with style.css).
const HIGHLIGHT_MS: f64 = 30000.0;
const DEFAULT_WS_PORT: u16 = 9001;
const FLUSH_MS: u32 = 250;
const MAX_ROWS: usize = 500;
const SETTINGS_KEY: &str = "loxmqttviewer.connection";
const PREFS_KEY: &str = "loxmqttviewer.prefs";
/// Values kept per row for the expanded view.
const HISTORY_LEN: usize = 10;

#[derive(Clone)]
struct HistEntry {
    timestamp: f64,
    value: Arc<str>,
}

/// Latest value of one row. `seq` is unique per received value.
#[derive(Clone)]
struct Msg {
    seq: u64,
    topic: Arc<str>,
    value: Arc<str>,
    mqtt_topic: Arc<str>,
    original: Arc<str>,
    timestamp: f64,
    /// Messages received for this row since the topic was subscribed.
    count: u32,
    /// Last values, newest first, including the current one. Filled in by `upsert`.
    history: Arc<[HistEntry]>,
}

impl PartialEq for Msg {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq
    }
}

impl TreeItem for Msg {
    fn mqtt_topic(&self) -> &str {
        &self.mqtt_topic
    }
    fn topic(&self) -> &str {
        &self.topic
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn timestamp(&self) -> f64 {
        self.timestamp
    }
}

type Table = HashMap<Arc<str>, Msg>;

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Theme {
    fn next(self) -> Self {
        match self {
            Theme::Auto => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Auto,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Theme::Auto => "Design: automatisch",
            Theme::Light => "Design: hell",
            Theme::Dark => "Design: dunkel",
        }
    }

    fn attr(self) -> &'static str {
        match self {
            Theme::Auto => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Prefs {
    loxone_syntax: bool,
    sort_by_date: bool,
    tree_view: bool,
    theme: Theme,
    /// Last entered topic, subscribed again on the next start.
    topic: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            loxone_syntax: true,
            sort_by_date: true,
            tree_view: false,
            theme: Theme::Auto,
            topic: String::new(),
        }
    }
}

fn is_valid_topic(t: &str) -> bool {
    !t.is_empty() && !t.contains(' ')
}

#[component]
pub fn App() -> impl IntoView {
    let connected = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Both views are kept up to date so switching the syntax is instant and loses nothing.
    let loxone_rows = RwSignal::new(Table::new());
    let raw_rows = RwSignal::new(Table::new());
    let next_seq = StoredValue::new(0u64);
    let filter_text = RwSignal::new(String::new());
    let expanded = RwSignal::new(HashSet::<Arc<str>>::new());
    let now = RwSignal::new(js_sys::Date::now());

    let prefs = load_prefs();
    let loxone_syntax = RwSignal::new(prefs.loxone_syntax);
    let sort_by_date = RwSignal::new(prefs.sort_by_date);
    let tree_view = RwSignal::new(prefs.tree_view);
    // Tree levels (MQTT topic paths) the user has opened; all others start collapsed.
    let opened = RwSignal::new(HashSet::<Arc<str>>::new());
    let theme = RwSignal::new(prefs.theme);
    if is_valid_topic(&prefs.topic) {
        // Applied as soon as the connection is up.
        client::set_topic(Some(prefs.topic.clone()));
    }
    let topic = RwSignal::new(prefs.topic);
    Effect::new(move |_| {
        let prefs = Prefs {
            loxone_syntax: loxone_syntax.get(),
            sort_by_date: sort_by_date.get(),
            tree_view: tree_view.get(),
            theme: theme.get(),
            topic: topic.get(),
        };
        apply_theme(prefs.theme);
        save_prefs(&prefs);
    });

    Interval::new(1000, move || now.set(js_sys::Date::now())).forget();
    Interval::new(FLUSH_MS, move || {
        let batch = client::take_pending();
        if batch.is_empty() {
            return;
        }
        let mut seq = next_seq.get_value();
        let mut raw = Vec::with_capacity(batch.len());
        let mut loxone = Vec::new();
        for m in batch {
            let mqtt_topic: Arc<str> = m.topic.as_str().into();
            seq += 1;
            raw.push(Msg {
                seq,
                topic: mqtt_topic.clone(),
                value: m.payload.clone(),
                mqtt_topic: mqtt_topic.clone(),
                original: m.payload.clone(),
                timestamp: m.timestamp,
                count: 1,
                history: Vec::new().into(),
            });
            for (t, v) in flatten_message(&m.topic, &m.payload) {
                seq += 1;
                loxone.push(Msg {
                    seq,
                    topic: t.into(),
                    value: v.into(),
                    mqtt_topic: mqtt_topic.clone(),
                    original: m.payload.clone(),
                    timestamp: m.timestamp,
                    count: 1,
                    history: Vec::new().into(),
                });
            }
        }
        next_seq.set_value(seq);
        raw_rows.update(|t| upsert(t, raw));
        loxone_rows.update(|t| upsert(t, loxone));
    })
    .forget();

    let form_url = RwSignal::new(String::new());
    let form_user = RwSignal::new(String::new());
    let form_pass = RwSignal::new(String::new());
    let settings_open = RwSignal::new(false);
    let fill_form = move |cfg: &Config| {
        form_url.set(cfg.url.clone());
        form_user.set(cfg.username.clone());
        form_pass.set(cfg.password.clone());
    };

    leptos::task::spawn_local(async move {
        let cfg = match load_saved_settings() {
            Some(saved) => saved,
            None => load_server_config().await,
        };
        fill_form(&cfg);
        settings_open.set(cfg.url.trim().is_empty());
        client::start(cfg, Sink { connected, error });
    });

    let save_settings = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        let cfg = Config {
            url: form_url.get_untracked().trim().to_string(),
            username: form_user.get_untracked(),
            password: form_pass.get_untracked(),
        };
        store_settings(Some(&cfg));
        settings_open.set(false);
        client::reconfigure(cfg);
    };
    let reset_settings = move |_| {
        store_settings(None);
        leptos::task::spawn_local(async move {
            let cfg = load_server_config().await;
            fill_form(&cfg);
            client::reconfigure(cfg);
        });
    };

    let on_topic = move |ev| {
        let t = event_target_value(&ev);
        topic.set(t.clone());
        if is_valid_topic(&t) {
            loxone_rows.set(Table::new());
            raw_rows.set(Table::new());
            expanded.set(HashSet::new());
            client::set_topic(Some(t));
        }
    };

    // All rows matching the filter, sorted.
    let matches = Memo::new(move |_| {
        let table = if loxone_syntax.get() {
            loxone_rows
        } else {
            raw_rows
        };
        let re = filter_text.with(|f| build_regex(f));
        let mut list: Vec<Msg> = table.with(|all| match &re {
            None => all.values().cloned().collect(),
            Some(r) => {
                // All rows flattened from one JSON message share its `original`; test it once.
                let mut original_hits = HashMap::<*const u8, bool>::new();
                all.values()
                    .filter(|m| {
                        r.is_match(&m.topic)
                            || r.is_match(&m.value)
                            || *original_hits
                                .entry(m.original.as_ptr())
                                .or_insert_with(|| r.is_match(&m.original))
                    })
                    .cloned()
                    .collect()
            }
        });
        if sort_by_date.get() {
            list.sort_by_key(|m| std::cmp::Reverse(m.seq));
        } else {
            list.sort_by_cached_key(|m| m.topic.to_lowercase());
        }
        list
    });
    // List view: the first MAX_ROWS matches.
    let visible = Memo::new(move |_| {
        if tree_view.get() {
            return Vec::new();
        }
        matches.with(|list| list.iter().take(MAX_ROWS).cloned().collect::<Vec<_>>())
    });
    // Tree view: built from all matches; only rows in opened levels count towards MAX_ROWS.
    // (lines to render, rows cut off by MAX_ROWS)
    let tree_rows = Memo::new(move |_| {
        if !tree_view.get() {
            return (Vec::new(), 0);
        }
        let by_date = sort_by_date.get();
        let lines = matches
            .with(|list| opened.with(|o| tree::tree_lines(list.iter().cloned(), o, by_date)));
        tree::limit_rows(lines, MAX_ROWS)
    });
    let total_count = move || matches.with(Vec::len);
    let hidden_count = move || {
        if tree_view.get() {
            tree_rows.with(|(_, hidden)| *hidden)
        } else {
            total_count() - visible.with(Vec::len)
        }
    };

    let status = move || {
        if connected.get() {
            ("status-pill ok", "Verbunden")
        } else if error.with(Option::is_some) {
            ("status-pill error", "Getrennt")
        } else {
            ("status-pill pending", "Verbinde …")
        }
    };

    view! {
        <header class="topbar">
            <div class="topbar-inner">
                <div class="brand">
                    <span class="brand-mark"></span>
                    "LoxMqttViewer"
                </div>
                <div class="topbar-actions">
                    <span class=move || status().0>
                        <span class="dot"></span>
                        {move || status().1}
                    </span>
                    <button
                        class="icon-btn"
                        title=move || theme.get().label()
                        aria-label=move || theme.get().label()
                        on:click=move |_| theme.update(|t| *t = t.next())
                    >
                        {move || match theme.get() {
                            Theme::Auto => icon(ICON_AUTO),
                            Theme::Light => icon(ICON_SUN),
                            Theme::Dark => icon(ICON_MOON),
                        }}
                    </button>
                    <button
                        class="icon-btn"
                        class:active=move || settings_open.get()
                        title="Verbindungseinstellungen"
                        aria-label="Verbindungseinstellungen"
                        on:click=move |_| settings_open.update(|o| *o = !*o)
                    >
                        {icon(ICON_SETTINGS)}
                    </button>
                </div>
            </div>
        </header>

        <main class="container">
            {move || {
                error.get().map(|e| view! {
                    <div class="banner">
                        <strong>{if connected.get() { "Hinweis" } else { "Nicht verbunden" }}</strong>
                        <span>{e}</span>
                    </div>
                })
            }}

            <Show when=move || settings_open.get()>
                <form class="card settings" on:submit=save_settings>
                    <h2>"Verbindung"</h2>
                    <label class="field">
                        <span>"Broker-URL"</span>
                        <input
                            prop:value=move || form_url.get()
                            on:input=move |ev| form_url.set(event_target_value(&ev))
                            placeholder="ws://192.168.178.25:9001/mqtt"
                        />
                    </label>
                    <div class="field-row">
                        <label class="field">
                            <span>"Benutzername"</span>
                            <input
                                prop:value=move || form_user.get()
                                on:input=move |ev| form_user.set(event_target_value(&ev))
                                autocomplete="username"
                            />
                        </label>
                        <label class="field">
                            <span>"Passwort"</span>
                            <input
                                type="password"
                                prop:value=move || form_pass.get()
                                on:input=move |ev| form_pass.set(event_target_value(&ev))
                                autocomplete="current-password"
                            />
                        </label>
                    </div>
                    <div class="settings-footer">
                        <span class="hint">"Wird nur in diesem Browser gespeichert."</span>
                        <div class="buttons">
                            <button type="button" class="btn" on:click=reset_settings>"Zurücksetzen"</button>
                            <button type="submit" class="btn primary">"Speichern & verbinden"</button>
                        </div>
                    </div>
                </form>
            </Show>

            <section class="card toolbar">
                <div class="field-row">
                    <label class="field">
                        <span>"Topic"</span>
                        <input
                            prop:value=move || topic.get()
                            on:input=on_topic
                            placeholder="Topic eingeben (z.B. sensor/#)"
                        />
                    </label>
                    <label class="field">
                        <span>"Suchfilter"</span>
                        <input
                            prop:value=move || filter_text.get()
                            on:input=move |ev| filter_text.set(event_target_value(&ev))
                            placeholder="Suchfilter (Regex)..."
                        />
                    </label>
                </div>
                <div class="toggles">
                    <Switch label="Loxone-Syntax verwenden" value=loxone_syntax />
                    <Switch label="Nach Datum sortieren" value=sort_by_date />
                    <Switch label="Baumansicht" value=tree_view />
                    <span class="count">{move || format!("{} Einträge", total_count())}</span>
                </div>
            </section>

            <Show
                when=move || tree_view.get()
                fallback=move || view! {
                    <ul class="rows">
                        <For
                            each=move || visible.get()
                            key=|m| m.seq
                            children=move |msg| view! { <Row msg now expanded /> }
                        />
                    </ul>
                }
            >
                <ul class="rows tree">
                    <For
                        each=move || tree_rows.get().0
                        key=tree_key
                        children=move |line| match line {
                            Line::Folder { path, name, depth, count, newest_timestamp, open, .. } => view! {
                                <FolderRow path name depth count newest_timestamp open now opened />
                            }
                            .into_any(),
                            Line::Leaf { item, label, depth } => view! {
                                <Row msg=item now expanded label depth />
                            }
                            .into_any(),
                        }
                    />
                </ul>
            </Show>

            <Show when=move || { hidden_count() > 0 }>
                <div class="more-hint">
                    {hidden_count} " weitere Einträge ausgeblendet – "
                    {move || if tree_view.get() { "Ebenen zuklappen oder Suchfilter verwenden" } else { "Suchfilter verwenden" }}
                </div>
            </Show>
            <Show when=move || { total_count() == 0 }>
                <div class="empty">
                    {move || if topic.with(String::is_empty) {
                        "Topic eingeben, um Nachrichten zu empfangen."
                    } else {
                        "Noch keine Nachrichten."
                    }}
                </div>
            </Show>
        </main>
    }
}

/// Inserts new values, carrying count and value history forward from the previous value.
fn upsert(table: &mut Table, rows: Vec<Msg>) {
    for mut m in rows {
        let entry = HistEntry {
            timestamp: m.timestamp,
            value: m.value.clone(),
        };
        let older = table.get(&m.topic).map(|prev| {
            m.count = prev.count.saturating_add(1);
            prev.history.clone()
        });
        m.history = std::iter::once(entry)
            .chain(older.iter().flat_map(|h| h.iter().cloned()))
            .take(HISTORY_LEN)
            .collect();
        table.insert(m.topic.clone(), m);
    }
}

/// Lines are recreated when anything they show changes (new message, opened, moved).
fn tree_key(line: &Line<Msg>) -> String {
    match line {
        Line::Folder {
            path,
            depth,
            count,
            newest_seq,
            open,
            ..
        } => format!("f\u{0}{path}\u{0}{depth}\u{0}{count}\u{0}{newest_seq}\u{0}{open}"),
        Line::Leaf { item, label, depth } => format!("r\u{0}{}\u{0}{depth}\u{0}{label}", item.seq),
    }
}

fn indent(depth: usize) -> String {
    format!("{}rem", depth as f32 * 1.25)
}

#[allow(clippy::too_many_arguments)]
#[component]
fn FolderRow(
    path: Arc<str>,
    name: Arc<str>,
    depth: usize,
    count: usize,
    newest_timestamp: f64,
    open: bool,
    now: RwSignal<f64>,
    opened: RwSignal<HashSet<Arc<str>>>,
) -> impl IntoView {
    let toggle = move |_| {
        opened.update(|s| {
            if !s.remove(&path) {
                s.insert(path.clone());
            }
        })
    };
    let age = (js_sys::Date::now() - newest_timestamp).max(0.0);
    let fresh = age < HIGHLIGHT_MS;
    let fade_delay = format!("-{age:.0}ms");
    view! {
        <li
            class="row folder"
            class:fresh=fresh
            class:open=open
            style:margin-left=indent(depth)
            style:animation-delay=fade_delay
        >
            <div class="row-main" on:click=toggle>
                <div class="folder-name">
                    <span class="chevron">{icon(ICON_CHEVRON)}</span>
                    <span class="topic">{name.to_string()}</span>
                </div>
                <div class="folder-meta">
                    <span class="age">{move || time_ago(now.get(), newest_timestamp)}</span>
                    <span class="msg-count" title="Einträge unterhalb dieser Ebene">{if count == 1 { "1 Eintrag".to_string() } else { format!("{count} Einträge") }}</span>
                </div>
            </div>
        </li>
    }
}

#[component]
fn Switch(label: &'static str, value: RwSignal<bool>) -> impl IntoView {
    view! {
        <label class="switch">
            <input
                type="checkbox"
                prop:checked=move || value.get()
                on:change=move |ev| value.set(event_target_checked(&ev))
            />
            <span class="track"><span class="thumb"></span></span>
            <span>{label}</span>
        </label>
    }
}

#[component]
fn Row(
    msg: Msg,
    now: RwSignal<f64>,
    expanded: RwSignal<HashSet<Arc<str>>>,
    /// Shown instead of the topic (tree view).
    #[prop(optional, into)]
    label: Option<Arc<str>>,
    /// Indentation level in the tree view.
    #[prop(optional)]
    depth: usize,
) -> impl IntoView {
    let Msg {
        topic,
        value,
        mqtt_topic,
        original,
        timestamp,
        count,
        history,
        ..
    } = msg;
    let show_original = original != value || looks_like_json(&original);
    let open_key = topic.clone();
    let is_open = Memo::new(move |_| expanded.with(|s| s.contains(&open_key)));
    let toggle_key = topic.clone();
    let toggle = move |_| {
        expanded.update(|s| {
            if !s.remove(&toggle_key) {
                s.insert(toggle_key.clone());
            }
        })
    };
    // Rows are recreated for every new value, so a CSS animation (resumed at the
    // row's current age) does the fade-out without a per-row timer.
    let age = (js_sys::Date::now() - timestamp).max(0.0);
    let fresh = age < HIGHLIGHT_MS;
    let fade_delay = format!("-{age:.0}ms");
    let (copy_topic, copy_value) = (topic.clone(), value.clone());
    let shown_topic = label.unwrap_or_else(|| topic.clone());

    view! {
        <li
            class="row"
            class:fresh=fresh
            class:open=move || is_open.get()
            style:margin-left=(depth > 0).then(|| indent(depth))
            style:animation-delay=fade_delay
        >
            <div class="row-main" on:click=toggle>
                <div class="row-text">
                    <div class="line">
                        <span class="topic" title=topic.to_string()>{shown_topic.to_string()}</span>
                        <CopyButton text=copy_topic />
                    </div>
                    <div class="line">
                        <span class="value" class:json=looks_like_json(&value)>{value.to_string()}</span>
                        <CopyButton text=copy_value />
                    </div>
                </div>
                <div class="row-meta">
                    <span class="time">{format_time(timestamp)}</span>
                    <span class="age">{move || time_ago(now.get(), timestamp)}</span>
                    <span class="msg-count" title="Empfangene Nachrichten seit dem Abonnieren">
                        {format!("{count}×")}
                    </span>
                </div>
            </div>
            <Show when=move || is_open.get()>
                <div class="details">
                    <div class="details-topic">{mqtt_topic.to_string()}</div>
                    <div class="details-title">
                        {match history.len() {
                            1 => "Letzter Wert".to_string(),
                            n => format!("Letzte {n} Werte"),
                        }}
                    </div>
                    <ol class="history">
                        {history
                            .iter()
                            .map(|h| {
                                let ts = h.timestamp;
                                view! {
                                    <li>
                                        <span class="h-time">{format_time(ts)}</span>
                                        <span class="h-age">{move || time_ago(now.get(), ts)}</span>
                                        <span class="h-value" class:json=looks_like_json(&h.value)>
                                            {h.value.to_string()}
                                        </span>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ol>
                    {show_original.then(|| view! {
                        <div class="details-title">"Nachricht"</div>
                        <pre>{pretty_payload(&original)}</pre>
                    })}
                </div>
            </Show>
        </li>
    }
}

#[component]
fn CopyButton(text: Arc<str>) -> impl IntoView {
    let copied = RwSignal::new(false);
    view! {
        <button
            class="copy-btn"
            class:copied=move || copied.get()
            title="Kopieren"
            aria-label="Kopieren"
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                copy_to_clipboard(&text);
                copied.set(true);
                Timeout::new(1200, move || {
                    let _ = copied.try_set(false);
                })
                .forget();
            }
        >
            {move || if copied.get() { icon(ICON_CHECK) } else { icon(ICON_COPY) }}
        </button>
    }
}

const ICON_COPY: &str = r#"<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#;
const ICON_CHEVRON: &str = r#"<polyline points="9 18 15 12 9 6"/>"#;
const ICON_CHECK: &str = r#"<polyline points="20 6 9 17 4 12"/>"#;
const ICON_SETTINGS: &str = r#"<line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/>"#;
const ICON_SUN: &str = r#"<circle cx="12" cy="12" r="5"/><line x1="12" y1="1" x2="12" y2="3"/><line x1="12" y1="21" x2="12" y2="23"/><line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/><line x1="1" y1="12" x2="3" y2="12"/><line x1="21" y1="12" x2="23" y2="12"/><line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/>"#;
const ICON_MOON: &str = r#"<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>"#;
const ICON_AUTO: &str =
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 1 0 18z" fill="currentColor"/>"#;

fn icon(paths: &'static str) -> AnyView {
    view! {
        <svg
            class="icon"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            inner_html=paths
        ></svg>
    }
    .into_any()
}

fn looks_like_json(s: &str) -> bool {
    matches!(s.trim_start().as_bytes().first(), Some(b'{' | b'['))
}

fn pretty_payload(s: &str) -> String {
    if looks_like_json(s) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(s) {
            if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                return pretty;
            }
        }
    }
    s.to_string()
}

fn apply_theme(theme: Theme) {
    if let Some(root) = document().document_element() {
        let _ = root.set_attribute("data-theme", theme.attr());
    }
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

fn load_prefs() -> Prefs {
    let mut prefs: Prefs = storage()
        .and_then(|s| s.get_item(PREFS_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    // The switches are also kept in the address (#lox=1&datum=1&baum=0). That survives
    // browsers that clear site data on exit and works the same for file:// and http.
    let hash = window().location().hash().unwrap_or_default();
    apply_hash(&mut prefs, &hash);
    prefs
}

fn save_prefs(prefs: &Prefs) {
    if let (Some(s), Ok(json)) = (storage(), serde_json::to_string(prefs)) {
        let _ = s.set_item(PREFS_KEY, &json);
    }
    let hash = prefs_hash(prefs);
    let win = window();
    if win.location().hash().unwrap_or_default() != hash {
        // replaceState: no new history entry per click.
        if let Ok(history) = win.history() {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&hash));
        }
    }
}

const HASH_KEYS: [&str; 3] = ["lox", "datum", "baum"];

fn prefs_hash(prefs: &Prefs) -> String {
    let flags = [prefs.loxone_syntax, prefs.sort_by_date, prefs.tree_view];
    let parts: Vec<String> = HASH_KEYS
        .iter()
        .zip(flags)
        .map(|(k, v)| format!("{k}={}", u8::from(v)))
        .collect();
    format!("#{}", parts.join("&"))
}

fn apply_hash(prefs: &mut Prefs, hash: &str) {
    for part in hash.trim_start_matches('#').split('&') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let v = match v {
            "1" => true,
            "0" => false,
            _ => continue,
        };
        match k {
            "lox" => prefs.loxone_syntax = v,
            "datum" => prefs.sort_by_date = v,
            "baum" => prefs.tree_view = v,
            _ => {}
        }
    }
}

/// Settings the user saved in this browser; they take precedence over config.json.
fn load_saved_settings() -> Option<Config> {
    let json = storage()?.get_item(SETTINGS_KEY).ok()??;
    serde_json::from_str(&json).ok()
}

fn store_settings(cfg: Option<&Config>) {
    let Some(storage) = storage() else {
        return;
    };
    let _ = match cfg.and_then(|c| serde_json::to_string(c).ok()) {
        Some(json) => storage.set_item(SETTINGS_KEY, &json),
        None => storage.remove_item(SETTINGS_KEY),
    };
}

/// config.json next to the page (written by the Docker container). When the page is
/// opened as a file there is none and no host to guess from, so the URL stays empty.
async fn load_server_config() -> Config {
    // The timestamp defeats browser caching; the server sends no cache headers.
    let url = format!("config.json?t={}", js_sys::Date::now() as u64);
    let mut cfg = match gloo_net::http::Request::get(&url).send().await {
        Ok(resp) if resp.ok() => resp.json::<Config>().await.unwrap_or_default(),
        _ => Config::default(),
    };
    let host = window().location().hostname().unwrap_or_default();
    if cfg.url.trim().is_empty() && !host.is_empty() {
        cfg.url = format!("ws://{host}:{DEFAULT_WS_PORT}/mqtt");
    }
    cfg
}

/// Case-insensitive regex, or `None` for an empty or invalid pattern (= no filter).
fn build_regex(pattern: &str) -> Option<regex::Regex> {
    if pattern.is_empty() {
        return None;
    }
    regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .ok()
}

fn format_time(ts: f64) -> String {
    js_sys::Date::new(&ts.into())
        .to_locale_time_string("de-DE")
        .into()
}

fn time_ago(now: f64, ts: f64) -> String {
    let s = ((now - ts) / 1000.0).floor().max(0.0) as u64;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min", s / 60),
        _ => format!("{} h", s / 3600),
    }
}

fn copy_to_clipboard(text: &str) {
    let win = window();
    let nav = win.navigator();
    let has_clipboard =
        js_sys::Reflect::get(&nav, &"clipboard".into()).is_ok_and(|c| !c.is_undefined());
    if has_clipboard && win.is_secure_context() {
        let _ = nav.clipboard().write_text(text);
        return;
    }
    // navigator.clipboard only exists on HTTPS/localhost; plain-HTTP LAN access needs execCommand.
    let doc = document();
    let Ok(el) = doc.create_element("textarea") else {
        return;
    };
    let ta: web_sys::HtmlTextAreaElement = el.unchecked_into();
    ta.set_value(text);
    let style = web_sys::HtmlElement::style(&ta);
    let _ = style.set_property("position", "fixed");
    let _ = style.set_property("opacity", "0");
    if let Some(body) = doc.body() {
        let _ = body.append_child(&ta);
        ta.select();
        let _ = doc
            .unchecked_ref::<web_sys::HtmlDocument>()
            .exec_command("copy");
        ta.remove();
    }
}
