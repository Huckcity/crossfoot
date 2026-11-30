//! Interior memoization for compiled components (simple types, patterns, content models).
//! Cloning a `SchemaSet` gives the clone an empty cache; `add_schema`/`compile` reset it.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crossfoot_xml::NodeId;
use regex::Regex;

use crate::content::Model;
use crate::simple::St;

#[derive(Default)]
struct Inner {
    builtins: HashMap<String, Arc<St>>,
    simple: HashMap<(usize, NodeId), Arc<St>>,
    patterns: HashMap<String, Option<Regex>>,
    models: HashMap<(usize, NodeId), Arc<Model>>,
}

#[derive(Default)]
pub(crate) struct Cache {
    inner: RwLock<Inner>,
}

impl Clone for Cache {
    fn clone(&self) -> Cache {
        Cache::default()
    }
}

impl Cache {
    fn read<R>(&self, f: impl FnOnce(&Inner) -> R) -> R {
        match self.inner.read() {
            Ok(g) => f(&g),
            Err(p) => f(&p.into_inner()),
        }
    }
    fn write<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        match self.inner.write() {
            Ok(mut g) => f(&mut g),
            Err(p) => f(&mut p.into_inner()),
        }
    }
    pub fn builtin_get(&self, local: &str) -> Option<Arc<St>> {
        self.read(|i| i.builtins.get(local).cloned())
    }
    pub fn builtin_put(&self, local: &str, st: Arc<St>) {
        self.write(|i| {
            i.builtins.insert(local.to_string(), st);
        })
    }
    pub fn simple_get(&self, doc: usize, node: NodeId) -> Option<Arc<St>> {
        self.read(|i| i.simple.get(&(doc, node)).cloned())
    }
    pub fn simple_put(&self, doc: usize, node: NodeId, st: Arc<St>) {
        self.write(|i| {
            i.simple.insert((doc, node), st);
        })
    }
    pub fn pattern(&self, p: &str) -> Option<Regex> {
        if let Some(r) = self.read(|i| i.patterns.get(p).cloned()) {
            return r;
        }
        let r = crate::simple::compile_pattern(p);
        self.write(|i| {
            i.patterns.insert(p.to_string(), r.clone());
        });
        r
    }
    pub fn model_get(&self, doc: usize, node: NodeId) -> Option<Arc<Model>> {
        self.read(|i| i.models.get(&(doc, node)).cloned())
    }
    pub fn model_put(&self, doc: usize, node: NodeId, m: Arc<Model>) {
        self.write(|i| {
            i.models.insert((doc, node), m);
        })
    }
}
