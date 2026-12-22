//! Puts one window's changes into a file another window may have written since: a change is what
//! differs between what the window last read or saved and what it saves now, and everything else
//! stays as the file has it.

use serde_json::{Map, Value};

/// What counts as one choice in a file, and so comes whole from one window or the other.
pub(super) enum Rule {
    /// The value as a whole.
    Whole,
    /// Every field by itself.
    Fields {
        /// Fields with a rule of their own; the others are taken whole.
        named: &'static [(&'static str, Rule)],
        /// Fields that are one choice together: a change of one takes all of them along.
        together: &'static [&'static [&'static str]],
    },
    /// Every field by the same rule.
    Each(&'static Rule),
    /// A list whose entries are told apart by their ID, each by the same rule.
    Entries {
        id: fn(&Value) -> String,
        entry: &'static Rule,
        /// Whether an entry this window changed comes back when another window removed it.
        comes_back: fn(was: &Value, now: &Value) -> bool,
    },
}

/// `saved` with what changed between `was` and `now`. None stands for a value that is not there,
/// as an argument and as the result.
pub(super) fn merge(
    rule: &Rule,
    was: Option<&Value>,
    now: Option<&Value>,
    saved: Option<&Value>,
) -> Option<Value> {
    if now == was {
        return saved.cloned();
    }
    let (Some(new), Some(saved)) = (now, saved) else {
        return now.cloned();
    };
    let merged = match rule {
        Rule::Whole => None,
        Rule::Fields { named, together } => fields(
            |key| {
                named
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, rule)| rule)
            },
            together,
            was.and_then(Value::as_object),
            new.as_object(),
            saved.as_object(),
        ),
        Rule::Each(rule) => fields(
            |_| Some(*rule),
            &[],
            was.and_then(Value::as_object),
            new.as_object(),
            saved.as_object(),
        ),
        Rule::Entries {
            id,
            entry,
            comes_back,
        } => entries(
            *id,
            entry,
            *comes_back,
            was.and_then(Value::as_array),
            new.as_array(),
            saved.as_array(),
        ),
    };
    merged.or_else(|| now.cloned())
}

/// None when either side holds something else than fields.
fn fields<'a>(
    rule_of: impl Fn(&str) -> Option<&'a Rule>,
    together: &[&[&str]],
    was: Option<&Map<String, Value>>,
    now: Option<&Map<String, Value>>,
    saved: Option<&Map<String, Value>>,
) -> Option<Value> {
    let (now, saved) = (now?, saved?);
    let was_of = |key: &str| was.and_then(|was| was.get(key));
    let taken_along = |key: &str| {
        together
            .iter()
            .filter(|keys| keys.contains(&key))
            .any(|keys| keys.iter().any(|&key| was_of(key) != now.get(key)))
    };
    let mut merged = saved.clone();
    for key in was.into_iter().flat_map(Map::keys).chain(now.keys()) {
        let value = if taken_along(key) {
            now.get(key).cloned()
        } else {
            let rule = rule_of(key).unwrap_or(&Rule::Whole);
            merge(rule, was_of(key), now.get(key), saved.get(key))
        };
        match value {
            Some(value) => merged.insert(key.clone(), value),
            None => merged.remove(key),
        };
    }
    Some(Value::Object(merged))
}

/// An entry of a list with its ID.
type Entry<'a> = (String, &'a Value);

/// The entries with their IDs. One that repeats an ID gets another, so none is lost.
fn with_ids(id: fn(&Value) -> String, list: &[Value]) -> Vec<Entry<'_>> {
    let mut entries: Vec<Entry> = Vec::with_capacity(list.len());
    for entry in list {
        let mut id = id(entry);
        while find(&entries, &id).is_some() {
            id.push('+');
        }
        entries.push((id, entry));
    }
    entries
}

fn find<'a>(list: &[Entry<'a>], id: &str) -> Option<&'a Value> {
    list.iter()
        .find(|(known, _)| known == id)
        .map(|(_, entry)| *entry)
}

/// The IDs of `list` that `other` has as well, in the order of `list`.
fn common<'a>(list: &'a [Entry], other: &[Entry]) -> Vec<&'a str> {
    list.iter()
        .map(|(id, _)| id.as_str())
        .filter(|id| find(other, id).is_some())
        .collect()
}

/// None when either side holds something else than a list.
fn entries(
    id: fn(&Value) -> String,
    rule: &Rule,
    comes_back: fn(&Value, &Value) -> bool,
    was: Option<&Vec<Value>>,
    now: Option<&Vec<Value>>,
    saved: Option<&Vec<Value>>,
) -> Option<Value> {
    let was = with_ids(id, was.map(Vec::as_slice).unwrap_or_default());
    let (now, saved) = (with_ids(id, now?), with_ids(id, saved?));
    // The file's order, unless this window sorted the list. What only the other list has goes
    // behind the entry it follows there.
    let sorted = common(&now, &was) != common(&was, &now);
    let (first, second) = if sorted {
        (&now, &saved)
    } else {
        (&saved, &now)
    };
    let mut order: Vec<&str> = first.iter().map(|(id, _)| id.as_str()).collect();
    let mut next = 0;
    for (id, _) in second {
        match order.iter().position(|known| *known == id.as_str()) {
            Some(at) => next = at + 1,
            None => {
                order.insert(next, id);
                next += 1;
            }
        }
    }
    let merged = order.into_iter().filter_map(|id| {
        let (was, now, saved) = (find(&was, id), find(&now, id), find(&saved, id));
        match (was, now, saved) {
            (Some(was), Some(now), None) if !comes_back(was, now) => None,
            _ => merge(rule, was, now, saved),
        }
    });
    Some(Value::Array(merged.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn merged(rule: &Rule, was: Value, now: Value, saved: Value) -> Value {
        merge(rule, Some(&was), Some(&now), Some(&saved)).unwrap()
    }

    #[test]
    fn only_what_this_window_changed_replaces_what_the_file_has() {
        let rule = Rule::Fields {
            named: &[],
            together: &[&["width", "height"]],
        };
        assert_eq!(
            merged(
                &rule,
                json!({"fps": 60, "hdr": false, "gone": 1, "codec": "Auto"}),
                json!({"fps": 120, "hdr": false, "codec": "Auto", "new": 2}),
                json!({"fps": 90, "hdr": true, "gone": 1, "theirs": 3}),
            ),
            // The codec another window removed stays away; this window did not touch it.
            json!({"fps": 120, "hdr": true, "new": 2, "theirs": 3}),
        );
        // A size is one choice: never the width of one window and the height of the other.
        assert_eq!(
            merged(
                &rule,
                json!({"width": 1920, "height": 1080}),
                json!({"width": 1920, "height": 1200}),
                json!({"width": 3840, "height": 2160}),
            ),
            json!({"width": 1920, "height": 1200}),
        );
        // Nothing changed here: the file stays, whatever it holds.
        assert_eq!(
            merged(&rule, json!({"fps": 60}), json!({"fps": 60}), json!([1])),
            json!([1])
        );
    }

    #[test]
    fn a_list_keeps_the_entries_of_both_windows() {
        fn rule(comes_back: fn(&Value, &Value) -> bool) -> Rule {
            Rule::Entries {
                id: |entry| entry["id"].to_string(),
                entry: &Rule::Fields {
                    named: &[],
                    together: &[],
                },
                comes_back,
            }
        }
        let was = json!([{"id": 1, "a": 1, "b": 1}, {"id": 2}, {"id": 3}, {"id": 4}]);
        // Here: 1 changed, 2 removed, 5 added at the end, 6 at the front.
        let now = json!([{"id": 6}, {"id": 1, "a": 2, "b": 1}, {"id": 3}, {"id": 4}, {"id": 5}]);
        // There: 1 changed, 3 removed, 7 added behind 1.
        let saved = json!([{"id": 1, "a": 1, "b": 3}, {"id": 7}, {"id": 2}, {"id": 4}]);
        assert_eq!(
            merged(&rule(|_, _| true), was.clone(), now, saved.clone()),
            json!([{"id": 6}, {"id": 1, "a": 2, "b": 3}, {"id": 7}, {"id": 4}, {"id": 5}]),
        );

        // Sorted here: this window's order, with the other's new entry behind the one it follows.
        let sorted = json!([{"id": 4}, {"id": 3, "c": 1}, {"id": 2}, {"id": 1, "a": 1, "b": 1}]);
        let four_one = json!([{"id": 4}, {"id": 2}, {"id": 1, "a": 1, "b": 3}, {"id": 7}]);
        let mut with_three = four_one.clone();
        with_three
            .as_array_mut()
            .unwrap()
            .insert(1, json!({"id": 3, "c": 1}));
        // An entry changed here and removed there comes back or stays away, as the list says.
        let comes_back = rule(|_, _| true);
        let stays_away = rule(|_, _| false);
        assert_eq!(
            merged(&comes_back, was.clone(), sorted.clone(), saved.clone()),
            with_three
        );
        assert_eq!(merged(&stays_away, was, sorted, saved), four_one);

        // Two entries with one ID are both kept.
        let twice = json!([{"id": 1, "a": 1}, {"id": 1, "a": 2}]);
        let mut added = twice.clone();
        added.as_array_mut().unwrap().push(json!({"id": 9}));
        assert_eq!(
            merged(&comes_back, twice.clone(), added.clone(), twice),
            added
        );
    }
}
