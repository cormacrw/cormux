use super::*;

fn turn(thread_id: &str) -> UsageEvent {
    UsageEvent::TurnEnded(Box::new(TurnRecord {
        thread_id: thread_id.into(),
        workspace_id: Some("w1".into()),
        repo: Some("app".into()),
        thread_role: Some("lead".into()),
        engine: "codex".into(),
        model: Some("gpt-5.5".into()),
        effort: None,
        outcome: TurnOutcome::Completed,
        stop_reason: None,
        duration_ms: 1500,
        first_output_ms: Some(300),
        tokens: Some(TurnTokens {
            input: 10,
            output: 20,
            ..TurnTokens::default()
        }),
        context_tokens: None,
        context_window: None,
        cost_usd: None,
        tool_calls: BTreeMap::from([("read".into(), 2)]),
        skills: BTreeMap::new(),
        mcp_servers: BTreeMap::new(),
        permission_requests: 0,
        queued_next: false,
    }))
}

fn lines(store: &Store, since_ms: Option<i64>) -> Vec<Value> {
    let mut out = Vec::new();
    let written = store.export_usage(&mut out, since_ms).unwrap();
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len() as u64, written);
    lines
}

#[test]
fn an_export_is_one_event_a_line_stamped_with_this_install_oldest_first() {
    let store = Store::in_memory().unwrap();
    store.insert_usage_event(&turn("t2"), 2_000).unwrap();
    store
        .insert_usage_event(
            &UsageEvent::AppStarted {
                version: "1.2.3".into(),
                os: "macos".into(),
                arch: "aarch64".into(),
            },
            1_000,
        )
        .unwrap();

    let exported = lines(&store, None);
    assert_eq!(exported.len(), 2);
    let device = store.usage_device_id().unwrap();
    assert_eq!(exported[0]["type"], "app_started");
    assert_eq!(exported[0]["version"], "1.2.3");
    assert_eq!(exported[0]["at"], "1970-01-01T00:00:01.000Z");
    assert_eq!(exported[1]["type"], "turn_ended");
    assert_eq!(exported[1]["at_ms"], 2_000);
    assert_eq!(exported[1]["model"], "gpt-5.5");
    assert_eq!(exported[1]["tokens"]["output"], 20);
    assert_eq!(exported[1]["tool_calls"]["read"], 2);
    for line in &exported {
        assert_eq!(line["device_id"], device.as_str());
        assert_eq!(line["app_version"], env!("CARGO_PKG_VERSION"));
        assert!(line["id"].as_str().is_some_and(|id| !id.is_empty()));
    }
    assert_ne!(exported[0]["id"], exported[1]["id"]);

    let recent = lines(&store, Some(1_500));
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["type"], "turn_ended");
}

#[test]
fn the_device_id_is_made_once_and_kept() {
    let store = Store::in_memory().unwrap();
    let first = store.usage_device_id().unwrap();
    assert_eq!(store.usage_device_id().unwrap(), first);
    assert!(uuid::Uuid::parse_str(&first).is_ok());
}

#[test]
fn the_summary_counts_turns_and_threads_since_the_oldest_event() {
    let store = Store::in_memory().unwrap();
    assert_eq!(store.usage_summary().unwrap().events, 0);
    assert_eq!(store.usage_summary().unwrap().since_ms, None);
    store.insert_usage_event(&turn("t1"), 5_000).unwrap();
    store.insert_usage_event(&turn("t1"), 6_000).unwrap();
    store
        .insert_usage_event(
            &UsageEvent::ThreadCreated {
                thread_id: "t1".into(),
                workspace_id: "w1".into(),
                repo: Some("app".into()),
                workspace_kind: "lead".into(),
                engine: "claude".into(),
                model: None,
                effort: None,
                started_by: StartedVia::SubThread,
            },
            4_000,
        )
        .unwrap();
    let summary = store.usage_summary().unwrap();
    assert_eq!((summary.events, summary.turns, summary.threads), (3, 2, 1));
    assert_eq!(summary.since_ms, Some(4_000.0));
    let logged = store.usage_events().unwrap();
    assert_eq!(logged[0].1["started_by"], "sub_thread");
}

#[test]
fn a_turn_reads_as_interrupted_whatever_it_ended_on_once_it_was_cancelled() {
    assert_eq!(
        turn_outcome(Some(&StopReason::EndTurn), false),
        TurnOutcome::Completed
    );
    assert_eq!(
        turn_outcome(Some(&StopReason::failed(None)), false),
        TurnOutcome::Failed
    );
    assert_eq!(turn_outcome(None, false), TurnOutcome::EngineExited);
    assert_eq!(
        turn_outcome(Some(&StopReason::EndTurn), true),
        TurnOutcome::Interrupted
    );
}

#[test]
fn a_tally_with_no_start_makes_no_turn() {
    let store = Store::in_memory().unwrap();
    assert!(
        turn_record(
            &store,
            "t1",
            TurnTally::default(),
            TurnEnding::default(),
            1_000
        )
        .is_none()
    );
}
