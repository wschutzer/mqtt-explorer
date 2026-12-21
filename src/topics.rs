// SPDX-License-Identifier: GPL-3.0-or-later
//! The topic tree shown in the Explorer tab.

use crate::util::{fmt_time, preview};
use std::collections::{HashMap, VecDeque};

pub const HISTORY_PER_TOPIC: usize = 25;
pub const TREE_PREVIEW: usize = 400;

pub struct Msg {
    pub ts: f64,
    pub payload: Vec<u8>,
    pub qos: u8,
    pub retain: bool,
    /// Size on the wire (payload may have been cut).
    pub size: usize,
}

/// A topic with its messages, on its way from one tree to another.
pub struct Moved {
    pub path: String,
    pub count: u64,
    pub history: VecDeque<Msg>,
}

pub struct Node {
    pub name: String,
    pub path: String,
    pub children: Vec<usize>,
    pub open: bool,
    pub depth: usize,
    pub count: u64,
    pub history: VecDeque<Msg>,
    pub preview: String,
    pub time: String,
    sort_key: (String, String),
}

#[derive(Default)]
pub struct TopicTree {
    pub nodes: Vec<Node>,
    roots: Vec<usize>,
    index: HashMap<String, usize>,
    /// Number of topics that received at least one message.
    pub topic_count: usize,
    rows: Vec<usize>,
    rows_dirty: bool,
    filter: String,
    /// Bumped whenever the visible rows change (lets the view cache layout).
    pub rows_gen: u64,
}

impl TopicTree {
    pub fn find(&self, path: &str) -> Option<usize> {
        self.index.get(path).copied()
    }

    fn ensure(&mut self, topic: &str) -> usize {
        if let Some(&i) = self.index.get(topic) {
            return i;
        }
        let mut parent: Option<usize> = None;
        let mut path = String::new();
        for (depth, part) in topic.split('/').enumerate() {
            if depth > 0 {
                path.push('/');
            }
            path.push_str(part);
            let idx = match self.index.get(&path) {
                Some(&i) => i,
                None => {
                    let key = (part.to_lowercase(), part.to_string());
                    let siblings = match parent {
                        Some(p) => &self.nodes[p].children,
                        None => &self.roots,
                    };
                    let pos = siblings.partition_point(|&c| self.nodes[c].sort_key < key);
                    let idx = self.nodes.len();
                    self.nodes.push(Node {
                        name: if part.is_empty() { "(empty)".into() } else { part.into() },
                        path: path.clone(),
                        children: Vec::new(),
                        open: depth == 0,
                        depth,
                        count: 0,
                        history: VecDeque::new(),
                        preview: String::new(),
                        time: String::new(),
                        sort_key: key,
                    });
                    match parent {
                        Some(p) => self.nodes[p].children.insert(pos, idx),
                        None => self.roots.insert(pos, idx),
                    }
                    self.index.insert(path.clone(), idx);
                    self.rows_dirty = true;
                    idx
                }
            };
            parent = Some(idx);
        }
        parent.expect("topic has at least one level")
    }

    /// Store a message. Returns `None` when the topic limit is reached.
    pub fn add(&mut self, topic: &str, msg: Msg, max_topics: usize) -> Option<usize> {
        let known = self.find(topic).is_some_and(|i| self.nodes[i].count > 0);
        if !known && self.topic_count >= max_topics {
            return None;
        }
        let idx = self.ensure(topic);
        let node = &mut self.nodes[idx];
        node.count += 1;
        if node.count == 1 {
            self.topic_count += 1;
        }
        node.preview = preview(&msg.payload, TREE_PREVIEW);
        node.time = fmt_time(msg.ts);
        node.history.push_back(msg);
        while node.history.len() > HISTORY_PER_TOPIC {
            node.history.pop_front();
        }
        Some(idx)
    }

    /// Take out every topic for which `pred` is true, with its messages.
    /// The rest of the tree (and which branches are open) is kept.
    pub fn split_off(&mut self, pred: impl Fn(&str) -> bool) -> Vec<Moved> {
        if !self.nodes.iter().any(|n| n.count > 0 && pred(&n.path)) {
            return Vec::new();
        }
        let old = std::mem::take(self);
        self.filter = old.filter;
        self.rows_dirty = true;
        let mut out = Vec::new();
        let mut open = HashMap::new();
        for n in old.nodes {
            open.insert(n.path.clone(), n.open);
            if n.count == 0 {
                continue;
            }
            let m = Moved { path: n.path, count: n.count, history: n.history };
            if pred(&m.path) {
                out.push(m);
            } else {
                self.put(m);
            }
        }
        for n in &mut self.nodes {
            if let Some(&o) = open.get(&n.path) {
                n.open = o;
            }
        }
        out
    }

    /// Put back topics taken out of a tree with `split_off`.
    pub fn put(&mut self, m: Moved) {
        let idx = self.ensure(&m.path);
        let node = &mut self.nodes[idx];
        if node.count == 0 && m.count > 0 {
            self.topic_count += 1;
        }
        node.count += m.count;
        let mut h = m.history;
        h.extend(std::mem::take(&mut node.history));
        h.make_contiguous().sort_by(|a, b| a.ts.total_cmp(&b.ts));
        while h.len() > HISTORY_PER_TOPIC {
            h.pop_front();
        }
        if let Some(last) = h.back() {
            node.preview = preview(&last.payload, TREE_PREVIEW);
            node.time = fmt_time(last.ts);
        }
        node.history = h;
    }

    pub fn clear(&mut self) {
        *self = TopicTree {
            filter: std::mem::take(&mut self.filter),
            ..Default::default()
        };
    }

    pub fn toggle(&mut self, idx: usize) {
        self.nodes[idx].open = !self.nodes[idx].open;
        self.rows_dirty = true;
    }

    pub fn set_all_open(&mut self, open: bool) {
        for n in &mut self.nodes {
            n.open = open;
        }
        self.rows_dirty = true;
    }

    /// Show only topics whose path contains `filter` (case-insensitive).
    pub fn set_filter(&mut self, filter: &str) {
        let f = filter.trim().to_lowercase();
        if f != self.filter {
            self.filter = f;
            self.rows_dirty = true;
        }
    }

    /// The visible rows (node indices), rebuilt only when needed.
    pub fn rows(&mut self) -> &[usize] {
        if self.rows_dirty {
            self.rows_dirty = false;
            let mut rows = std::mem::take(&mut self.rows);
            rows.clear();
            for &r in &self.roots {
                if self.filter.is_empty() {
                    self.walk_open(r, &mut rows);
                } else {
                    self.walk_filter(r, &mut rows);
                }
            }
            self.rows = rows;
            self.rows_gen += 1;
        }
        &self.rows
    }

    fn walk_open(&self, idx: usize, out: &mut Vec<usize>) {
        out.push(idx);
        if self.nodes[idx].open {
            for &c in &self.nodes[idx].children {
                self.walk_open(c, out);
            }
        }
    }

    fn walk_filter(&self, idx: usize, out: &mut Vec<usize>) -> bool {
        let mark = out.len();
        out.push(idx);
        let mut any = self.nodes[idx].path.to_lowercase().contains(&self.filter);
        for &c in &self.nodes[idx].children {
            any |= self.walk_filter(c, out);
        }
        if !any {
            out.truncate(mark);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg() -> Msg {
        Msg { ts: 0.0, payload: b"1".to_vec(), qos: 0, retain: false, size: 1 }
    }

    #[test]
    fn tree() {
        let mut t = TopicTree::default();
        t.add("b/x", msg(), 10);
        t.add("a/y", msg(), 10);
        t.add("a/X", msg(), 10);
        assert_eq!(t.topic_count, 3);
        // roots are open, sorted case-insensitively
        let names: Vec<_> = t.rows().to_vec().into_iter().map(|i| t.nodes[i].path.clone()).collect();
        assert_eq!(names, ["a", "a/X", "a/y", "b", "b/x"]);
        t.set_filter("y");
        let names: Vec<_> = t.rows().to_vec().into_iter().map(|i| t.nodes[i].path.clone()).collect();
        assert_eq!(names, ["a", "a/y"]);
        assert!(t.add("c", msg(), 3).is_none());
        assert!(t.add("a/y", msg(), 3).is_some());
    }

    #[test]
    fn split_and_put() {
        let mut t = TopicTree::default();
        for topic in ["a/x", "a/y", "b/z"] {
            t.add(topic, msg(), 10);
        }
        let i = t.find("a").unwrap();
        t.toggle(i); // close "a"
        let moved = t.split_off(|p| p.starts_with("a/x"));
        assert_eq!(moved.len(), 1);
        assert_eq!(t.topic_count, 2);
        assert!(t.find("a/x").is_none());
        assert!(!t.nodes[t.find("a").unwrap()].open, "open state kept");
        let mut u = TopicTree::default();
        for m in moved {
            u.put(m);
        }
        assert_eq!(u.topic_count, 1);
        assert_eq!(u.nodes[u.find("a/x").unwrap()].history.len(), 1);
    }

    #[test]
    fn digits_and_symbols_are_distinct() {
        let mut t = TopicTree::default();
        for topic in ["lights/backyard1", "lights/backyard2", "lights/backyard", "lights/back-yard", "lights/back_yard", "lights/back yard"] {
            t.add(topic, msg(), 100);
        }
        assert_eq!(t.topic_count, 6);
        let names: Vec<_> = t.rows().to_vec().into_iter().map(|i| t.nodes[i].name.clone()).collect();
        eprintln!("{names:?}");
        assert_eq!(names.len(), 7);
    }
}
