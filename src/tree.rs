use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What the tree view needs to know about one row.
pub trait TreeItem: Clone {
    /// MQTT topic the row came from; its `/` levels form the tree.
    fn mqtt_topic(&self) -> &str;
    /// Row topic (in Loxone syntax e.g. `a_b_key` for JSON key `key` of `a/b`).
    fn topic(&self) -> &str;
    fn seq(&self) -> u64;
    fn timestamp(&self) -> f64;
}

/// One line of the rendered tree, in display order.
#[derive(Clone, Debug, PartialEq)]
pub enum Line<T> {
    Folder {
        /// Full MQTT topic of this level, e.g. `home/kitchen`.
        path: Arc<str>,
        name: Arc<str>,
        depth: usize,
        /// Rows below this level.
        count: usize,
        /// Newest row below this level.
        newest_seq: u64,
        newest_timestamp: f64,
        open: bool,
    },
    Leaf {
        item: T,
        label: Arc<str>,
        depth: usize,
    },
}

struct Node<T> {
    name: Arc<str>,
    path: Arc<str>,
    rows: Vec<T>,
    children: Vec<Node<T>>,
    index: HashMap<Arc<str>, usize>,
    count: usize,
    newest_seq: u64,
    newest_timestamp: f64,
}

impl<T: TreeItem> Node<T> {
    fn new(name: Arc<str>, path: Arc<str>) -> Self {
        Node {
            name,
            path,
            rows: Vec::new(),
            children: Vec::new(),
            index: HashMap::new(),
            count: 0,
            newest_seq: 0,
            newest_timestamp: 0.0,
        }
    }

    fn insert(&mut self, item: T) {
        self.count += 1;
        if item.seq() > self.newest_seq {
            self.newest_seq = item.seq();
            self.newest_timestamp = item.timestamp();
        }
        let mut node = self;
        let topic: Arc<str> = item.mqtt_topic().into();
        let mut end = 0;
        for segment in topic.split('/') {
            end += segment.len();
            let i = match node.index.get(segment) {
                Some(&i) => i,
                None => {
                    let name: Arc<str> = segment.into();
                    node.children
                        .push(Node::new(name.clone(), topic[..end].into()));
                    node.index.insert(name, node.children.len() - 1);
                    node.children.len() - 1
                }
            };
            end += 1; // the '/'
            node = &mut node.children[i];
            node.count += 1;
            if item.seq() > node.newest_seq {
                node.newest_seq = item.seq();
                node.newest_timestamp = item.timestamp();
            }
        }
        node.rows.push(item);
    }

    fn sort(&mut self, by_date: bool) {
        if by_date {
            self.children
                .sort_by_key(|c| std::cmp::Reverse(c.newest_seq));
        } else {
            self.children.sort_by_cached_key(|c| c.name.to_lowercase());
        }
        for c in &mut self.children {
            c.sort(by_date);
        }
    }

    fn emit(self, depth: usize, opened: &HashSet<Arc<str>>, out: &mut Vec<Line<T>>) {
        for mut c in self.children {
            // A topic without sub-levels and a single plain value is shown as a plain row.
            if c.children.is_empty() && c.rows.len() == 1 && json_key(&c.rows[0]).is_none() {
                let item = c.rows.pop().unwrap();
                out.push(Line::Leaf {
                    item,
                    label: display_name(&c.name),
                    depth,
                });
                continue;
            }
            let open = opened.contains(&c.path);
            out.push(Line::Folder {
                path: c.path.clone(),
                name: display_name(&c.name),
                depth,
                count: c.count,
                newest_seq: c.newest_seq,
                newest_timestamp: c.newest_timestamp,
                open,
            });
            if !open {
                continue;
            }
            for item in std::mem::take(&mut c.rows) {
                let label = json_key(&item).unwrap_or_else(|| display_name(&c.name));
                out.push(Line::Leaf {
                    item,
                    label,
                    depth: depth + 1,
                });
            }
            c.emit(depth + 1, opened, out);
        }
    }
}

fn display_name(name: &Arc<str>) -> Arc<str> {
    if name.is_empty() {
        "(leer)".into()
    } else {
        name.clone()
    }
}

/// For rows flattened from a JSON message: the part of the row topic after the MQTT topic.
fn json_key<T: TreeItem>(item: &T) -> Option<Arc<str>> {
    let prefix = item.mqtt_topic().replace('/', "_");
    match item.topic().strip_prefix(prefix.as_str()) {
        Some("") => None,
        Some(rest) => Some(rest.strip_prefix('_').unwrap_or(rest).into()),
        // Topic not derived from the MQTT topic (raw view uses it unchanged): no key.
        None if item.topic() == item.mqtt_topic() => None,
        None => Some(item.topic().into()),
    }
}

/// Arranges rows by the `/` levels of their MQTT topic. Rows keep their order within a level;
/// levels are ordered by newest message (`by_date`) or by name. Levels are collapsed unless
/// their path is in `opened`.
pub fn tree_lines<T: TreeItem>(
    items: impl IntoIterator<Item = T>,
    opened: &HashSet<Arc<str>>,
    by_date: bool,
) -> Vec<Line<T>> {
    let mut root = Node::new("".into(), "".into());
    for item in items {
        root.insert(item);
    }
    root.sort(by_date);
    let mut out = Vec::new();
    root.emit(0, opened, &mut out);
    out
}

/// Cuts the lines after `max` rows (leaves). Returns the kept lines and the number of rows cut off.
/// Rows inside collapsed levels are not lines and therefore never count.
pub fn limit_rows<T>(mut lines: Vec<Line<T>>, max: usize) -> (Vec<Line<T>>, usize) {
    let mut rows = 0;
    let cut = lines.iter().position(|l| {
        if matches!(l, Line::Leaf { .. }) {
            rows += 1;
        }
        rows > max
    });
    let Some(cut) = cut else {
        return (lines, 0);
    };
    let hidden = lines[cut..]
        .iter()
        .filter(|l| matches!(l, Line::Leaf { .. }))
        .count();
    lines.truncate(cut);
    (lines, hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct It(&'static str, &'static str, u64);

    impl TreeItem for It {
        fn mqtt_topic(&self) -> &str {
            self.0
        }
        fn topic(&self) -> &str {
            self.1
        }
        fn seq(&self) -> u64 {
            self.2
        }
        fn timestamp(&self) -> f64 {
            self.2 as f64
        }
    }

    fn render(lines: &[Line<It>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Folder {
                    name,
                    depth,
                    count,
                    open,
                    ..
                } => format!(
                    "{}{} {name} ({count})",
                    "  ".repeat(*depth),
                    if *open { "v" } else { ">" }
                ),
                Line::Leaf { label, depth, .. } => format!("{}- {label}", "  ".repeat(*depth)),
            })
            .collect()
    }

    fn all_open() -> HashSet<Arc<str>> {
        [
            "home",
            "home/kitchen",
            "nibe",
            "nibe/status",
            "nibe/single",
            "a",
            "",
            "x",
        ]
        .into_iter()
        .map(Into::into)
        .collect()
    }

    #[test]
    fn raw_topics_by_name() {
        let items = vec![
            It("home/kitchen/temp", "home/kitchen/temp", 1),
            It("home/bath", "home/bath", 2),
            It("home/kitchen", "home/kitchen", 3),
            It("other", "other", 4),
        ];
        let lines = tree_lines(items, &all_open(), false);
        assert_eq!(
            render(&lines),
            [
                "v home (3)",
                "  - bath",
                "  v kitchen (2)",
                "    - kitchen",
                "    - temp",
                "- other",
            ]
        );
    }

    #[test]
    fn loxone_json_keys_and_date_order() {
        let items = vec![
            It("nibe/status", "nibe_status_BM", 5),
            It("nibe/status", "nibe_status_Hz", 4),
            It("nibe/single", "nibe_single_x", 3),
            It("strom", "strom", 2),
        ];
        let lines = tree_lines(items, &all_open(), true);
        assert_eq!(
            render(&lines),
            [
                "v nibe (3)",
                "  v status (2)",
                "    - BM",
                "    - Hz",
                "  v single (1)",
                "    - x",
                "- strom",
            ]
        );
    }

    #[test]
    fn collapsed_levels_hide_content() {
        let items = vec![It("a/b/c", "a/b/c", 1), It("a/d", "a/d", 2)];
        let opened: HashSet<Arc<str>> = ["a".into()].into();
        let lines = tree_lines(items.clone(), &opened, false);
        assert_eq!(render(&lines), ["v a (2)", "  > b (1)", "  - d"]);
        match &lines[1] {
            Line::Folder { path, .. } => assert_eq!(&**path, "a/b"),
            _ => panic!(),
        }
        // Nothing opened: everything collapsed.
        assert_eq!(
            render(&tree_lines(items, &HashSet::new(), false)),
            ["> a (2)"]
        );
    }

    #[test]
    fn limit_counts_only_visible_rows() {
        let items: Vec<It> = vec![
            It("a/1", "a/1", 1),
            It("a/2", "a/2", 2),
            It("b/1", "b/1", 3),
            It("b/2", "b/2", 4),
            It("c", "c", 5),
        ];
        // `a` collapsed: its rows don't count.
        let opened: HashSet<Arc<str>> = ["b".into()].into();
        let (lines, hidden) = limit_rows(tree_lines(items.clone(), &opened, false), 2);
        assert_eq!(render(&lines), ["> a (2)", "v b (2)", "  - 1", "  - 2"]);
        assert_eq!(hidden, 1);
        let (lines, hidden) = limit_rows(tree_lines(items, &HashSet::new(), false), 2);
        assert_eq!(render(&lines), ["> a (2)", "> b (2)", "- c"]);
        assert_eq!(hidden, 0);
    }

    #[test]
    fn empty_levels() {
        let items = vec![It("/x", "/x", 1)];
        let lines = tree_lines(items, &all_open(), false);
        assert_eq!(render(&lines), ["v (leer) (1)", "  - x"]);
    }
}
