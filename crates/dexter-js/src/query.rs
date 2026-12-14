//! Selector queries over the elements the host registered.
use super::select::{self, Node};
use super::*;

struct El<'a> {
    rt: &'a Runtime,
    key: &'a Text,
}
impl Node for El<'_> {
    fn tag(&self) -> &str {
        &self.rt.elements[self.key].tag
    }
    fn attr(&self, name: &str) -> Option<&str> {
        let e = &self.rt.elements[self.key];
        if name == "class" {
            return Some(&e.class);
        }
        e.attrs
            .iter()
            .find(|(k, _)| &**k == name)
            .map(|(_, v)| &**v)
    }
    fn up(&self) -> Option<(Self, bool)> {
        let e = &self.rt.elements[self.key];
        let (key, _) = self
            .rt
            .elements
            .get_key_value(e.parent.as_ref()?)
            .filter(|(k, _)| &***k != DOCUMENT)?;
        Some((El { rt: self.rt, key }, e.direct))
    }
}

impl Runtime {
    pub(super) fn attribute(&self, key: &Text, name: &str) -> Option<Text> {
        let e = &self.elements[key];
        if name == "class" {
            return Some(e.class.clone());
        }
        e.attrs
            .iter()
            .find(|(k, _)| &**k == name)
            .map(|(_, v)| v.clone())
    }
    fn is_below(&self, key: &Text, root: &Text) -> bool {
        let mut cur = self.elements[key].parent.clone();
        for _ in 0..MAX_ELEMENTS + 1 {
            match cur {
                Some(p) if &p == root => return true,
                Some(p) => cur = self.elements.get(&p).and_then(|e| e.parent.clone()),
                None => return false,
            }
        }
        false
    }
    pub(super) fn select(&mut self, target: &Value, key: &str, args: &[Value]) -> Result<Value> {
        let src = self.stringify(args.first().unwrap_or(&Undefined))?;
        let list = match select::parse(&src) {
            Ok(l) => l,
            Err(e) => {
                return self.throw(
                    "SyntaxError",
                    &format!("'{src}' is not a valid selector: {e}"),
                );
            }
        };
        self.spend(self.order.len())?;
        let hit = |rt: &Runtime, k: &Text| select::matches(&list, &El { rt, key: k });
        match (target, key) {
            (Element(id), "matches") => Ok(Bool(hit(self, id))),
            (Element(id), "closest") => {
                let mut cur = Some(id.clone());
                while let Some(k) = cur {
                    if &*k == DOCUMENT {
                        break;
                    }
                    if hit(self, &k) {
                        return Ok(Element(k));
                    }
                    cur = self.elements[&k].parent.clone();
                }
                Ok(Null)
            }
            _ => {
                let scope = match target {
                    Element(id) => Some(id.clone()),
                    _ => None,
                };
                let mut found = vec![];
                for k in &self.order {
                    if scope.as_ref().is_some_and(|r| !self.is_below(k, r)) {
                        continue;
                    }
                    if hit(self, k) {
                        found.push(Element(k.clone()));
                        if key == "querySelector" {
                            break;
                        }
                    }
                }
                if key == "querySelector" {
                    Ok(found.pop().unwrap_or(Null))
                } else {
                    self.list(found)
                }
            }
        }
    }
}
