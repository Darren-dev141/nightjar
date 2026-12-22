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
}
