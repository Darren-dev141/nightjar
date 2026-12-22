//! Nothing changes without a click, and an undo never overwrites a newer change.
use super::*;
use std::{cell::RefCell, collections::BTreeMap};

type Settings = RefCell<BTreeMap<String, String>>;

fn change(setting: &'static str, from: Option<&str>, to: Option<&str>) -> Change {
    Change {
        setting,
        label: setting.to_uppercase(),
        from: from.map(str::to_owned),
        to: to.map(str::to_owned),
        from_words: from.unwrap_or("default").to_owned(),
        to_words: to.unwrap_or("default").to_owned(),
    }
}

fn run(
    proposals: &mut Proposals,
    settings: &Settings,
    id: &str,
    apply: bool,
) -> Result<(), Refusal> {
    let read = |key: &str| settings.borrow().get(key).cloned();
    let mut save = |steps: &[Step]| {
        for step in steps {
            match &step.next {
                Some(value) => settings
                    .borrow_mut()
                    .insert(step.setting.into(), value.clone()),
                None => settings.borrow_mut().remove(step.setting),
            };
        }
        Ok(())
    };
    if apply {
        proposals.apply(id, 0, &read, &mut save)
    } else {
        proposals.undo(id, &read, &mut save)
    }
}

fn two_changes() -> (Proposals, Settings, String) {
    let settings = Settings::default();
    settings.borrow_mut().insert("a".into(), "1".into());
    let mut proposals = Proposals::default();
    let id = proposals.add(
        None,
        vec![
            change("a", Some("1"), Some("2")),
            change("b", None, Some("x")),
        ],
        "why".into(),
        0,
    );
    (proposals, settings, id)
}

#[test]
fn a_change_while_saving_is_refused_by_its_label_and_leaves_the_proposal_open() {
    let (mut proposals, settings, id) = two_changes();
    let read = |key: &str| settings.borrow().get(key).cloned();
    let refused = proposals.apply(&id, 0, &read, &mut |steps| {
        assert_eq!(steps[0].expected.as_deref(), Some("1"));
        Err(Refusal::Changed(steps[0].setting.into()))
    });
    assert_eq!(refused, Err(Refusal::Changed("A".into())));
    assert!(proposals.waiting(0));
}

#[test]
fn applies_all_and_undoes_all_once() {
    let (mut proposals, settings, id) = two_changes();
    let before = settings.borrow().clone();
    assert!(proposals.waiting(0));
    assert_eq!(settings.borrow()["a"], "1", "proposing changes nothing");
    run(&mut proposals, &settings, &id, true).unwrap();
    assert_eq!(settings.borrow()["a"], "2");
    assert_eq!(settings.borrow()["b"], "x");
    assert_eq!(
        run(&mut proposals, &settings, &id, true),
        Err(Refusal::Gone),
        "a second click"
    );
    run(&mut proposals, &settings, &id, false).unwrap();
    assert_eq!(
        *settings.borrow(),
        before,
        "an unset setting is unset again"
    );
    assert_eq!(
        run(&mut proposals, &settings, &id, false),
        Err(Refusal::Gone)
    );
    assert_eq!(proposals.list(0)[0].state, State::Undone);
}

#[test]
fn a_newer_change_of_the_owners_wins() {
    let (mut proposals, settings, id) = two_changes();
    settings.borrow_mut().insert("b".into(), "mine".into());
    assert_eq!(
        run(&mut proposals, &settings, &id, true),
        Err(Refusal::Changed("B".into()))
    );
    assert_eq!(settings.borrow()["a"], "1", "all or nothing");

    settings.borrow_mut().remove("b");
    run(&mut proposals, &settings, &id, true).unwrap();
    settings.borrow_mut().insert("a".into(), "3".into());
    assert_eq!(
        run(&mut proposals, &settings, &id, false),
        Err(Refusal::Changed("A".into()))
    );
    assert_eq!(settings.borrow()["b"], "x");
}

#[test]
fn a_failed_save_leaves_the_proposal_open() {
    let (mut proposals, _, id) = two_changes();
    let read = |key: &str| (key == "a").then(|| "1".to_owned());
    let refused = proposals.apply(&id, 0, &read, &mut |_| {
        Err(Refusal::Failed("disk full".into()))
    });
    assert_eq!(refused, Err(Refusal::Failed("disk full".into())));
    assert!(proposals.waiting(0));
}

#[test]
fn declined_and_lapsed_proposals_cannot_be_applied() {
    let (mut proposals, settings, id) = two_changes();
    proposals.decline(&id, 0).unwrap();
    assert_eq!(
        run(&mut proposals, &settings, &id, true),
        Err(Refusal::Gone)
    );
    let late = proposals.add(None, vec![change("a", Some("1"), Some("2"))], "y".into(), 0);
    let read = |_: &str| Some("1".to_owned());
    assert_eq!(
        proposals.apply(&late, WAIT_MS, &read, &mut |_| Ok(())),
        Err(Refusal::Gone)
    );
    let kept = proposals.add(None, vec![change("a", Some("1"), Some("2"))], "y".into(), 5);
    proposals.keep_since(Some(5));
    assert!(proposals.waiting(5), "{kept}: of the access in force");
    proposals.keep_since(Some(6));
    assert!(!proposals.waiting(6), "of the access before");
    let ended = proposals.add(None, vec![change("a", Some("1"), Some("2"))], "y".into(), 0);
    proposals.keep_since(None);
    assert_eq!(
        run(&mut proposals, &settings, &ended, true),
        Err(Refusal::Gone)
    );
}

#[test]
fn the_list_is_bounded() {
    let mut proposals = Proposals::default();
    for _ in 0..MAX_KEPT + 5 {
        proposals.add(None, vec![change("a", None, Some("2"))], "y".into(), 0);
    }
    let list = proposals.list(0);
    assert_eq!(list.len(), MAX_KEPT);
    assert_eq!(list[0].id, format!("change-{}", MAX_KEPT + 5));
}

#[test]
fn the_text_an_assistant_reads_has_no_device_id() {
    let proposal = Proposal {
        id: "change-1".into(),
        state: State::Waiting,
        device: Some("secret-uuid".into()),
        changes: vec![change("a", None, Some("2"))],
        reason: "why".into(),
        asked_ms: 5,
    };
    let text = serde_json::to_string(&proposal).unwrap();
    assert!(!text.contains("secret-uuid"), "{text}");
    assert!(text.contains(r#""from":"default","to":"2""#), "{text}");
}
