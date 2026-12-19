//! Live display metadata only. The harness owns the queue and confirms all changes.
use super::uuid_v4;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
struct Row {
    text: String,
    id: String,
    spent: bool,
}

#[derive(Default, Debug)]
pub(super) struct Links {
    live: [Vec<Row>; 2],
    departed: VecDeque<(usize, Row)>,
    pub edit: Option<(Vec<String>, Vec<String>)>,
}

impl Links {
    pub fn ids(&self) -> Vec<&str> {
        self.live.iter().flatten().map(|r| r.id.as_str()).collect()
    }

    pub fn sync(&mut self, steering: &[String], follow: &[String]) {
        let replacing = self
            .edit
            .as_ref()
            .is_some_and(|(a, b)| a == steering && b == follow);
        if replacing {
            self.edit = None;
        }
        for (lane, after) in [steering, follow].into_iter().enumerate() {
            let before = std::mem::take(&mut self.live[lane]);
            let changes = before
                .iter()
                .zip(after)
                .filter(|(r, t)| &r.text != *t)
                .count();
            let positional = (before.len() <= after.len() && changes == 0)
                || (replacing && before.len() == after.len() && changes == 1);
            let unique = |text: &str| {
                before.iter().filter(|r| r.text == text).count() == 1
                    && after.iter().filter(|t| *t == text).count() <= 1
            };
            self.live[lane] = after
                .iter()
                .enumerate()
                .map(|(i, text)| {
                    let old = if positional {
                        before.get(i)
                    } else {
                        before.iter().find(|r| &r.text == text && unique(text))
                    };
                    Row {
                        text: text.clone(),
                        id: old.map_or_else(uuid_v4, |r| r.id.clone()),
                        spent: old.is_some_and(|r| r.spent)
                            || (!positional
                                && old.is_none()
                                && before.iter().any(|r| &r.text == text)),
                    }
                })
                .collect();
            if !replacing {
                for row in &before {
                    if !row.spent && !after.contains(&row.text) && unique(&row.text) {
                        if self.departed.len() == 64 {
                            self.departed.pop_front();
                        }
                        self.departed.push_back((lane, row.clone()));
                    }
                }
            }
        }
    }

    pub fn take(&mut self, text: &str, steer: bool) -> Option<String> {
        let lane = usize::from(!steer);
        let mut found = Vec::new();
        self.departed.retain(|(kind, row)| {
            if *kind != lane || row.text != text {
                return true;
            }
            found.push(row.id.clone());
            false
        });
        for row in &mut self.live[lane] {
            if row.text == text {
                if !row.spent {
                    found.push(row.id.clone());
                }
                row.spent = true;
            }
        }
        if found.len() == 1 { found.pop() } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn either_order_once() {
        for first in [true, false] {
            for steer in [true, false] {
                let mut links = Links::default();
                let one = ["a".to_string()];
                if steer {
                    links.sync(&one, &[]);
                } else {
                    links.sync(&[], &one);
                }
                let id = links.ids()[0].to_string();
                if first {
                    links.sync(&[], &[]);
                }
                assert_eq!(links.take("a", steer), Some(id));
                links.sync(&[], &[]);
                assert!(links.take("a", steer).is_none());
            }
        }
    }
    #[test]
    fn edit_remove_cancel_and_abort() {
        let mut l = Links::default();
        l.sync(&[], &["a".into(), "b".into()]);
        let id = l.ids()[1].to_owned();
        l.edit = Some((vec![], vec!["b".into()]));
        l.sync(&[], &["b".into()]);
        assert_eq!(l.ids(), [&id]);
        assert!(l.take("a", false).is_none());
        l.edit = Some((vec![], vec!["c".into()]));
        l.sync(&[], &["c".into()]);
        assert_eq!(l.ids(), [&id]);
        l.edit = Some((vec![], vec![]));
        l.edit = None;
        l.sync(&[], &[]);
        assert_eq!(l.take("c", false), Some(id));
        l.sync(&[], &["d".into()]);
        l = Links::default();
        assert!(l.take("d", false).is_none());
    }
    #[test]
    fn duplicates_and_bounds() {
        let mut l = Links::default();
        l.sync(&[], &["a".into(), "a".into()]);
        assert_ne!(l.ids()[0], l.ids()[1]);
        l.sync(&[], &["a".into()]);
        assert!(l.take("a", false).is_none());
        for n in 0..100 {
            l.sync(&[], &[n.to_string()]);
            l.sync(&[], &[]);
        }
        assert_eq!(l.departed.len(), 64);
        assert!(l.take("0", false).is_none());
    }
}
