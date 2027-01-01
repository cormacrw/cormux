use std::collections::BTreeMap;

use super::*;
use crate::engines::TurnTokens;
use crate::usage_log::{ApprovalOutcome, StartedVia, TurnOutcome, TurnRecord, UsageEvent};

/// 2026-12-31 15:00 UTC.
const NOW: i64 = 1_798_729_200_000;
const HOUR: i64 = 3_600_000;

struct Turn {
    model: &'static str,
    engine: &'static str,
    effort: Option<&'static str>,
    repo: Option<&'static str>,
    outcome: TurnOutcome,
    input: u64,
    output: u64,
    cost: Option<f64>,
    tools: &'static [(&'static str, u32)],
}

const BASE: Turn = Turn {
    model: "opus",
    engine: "claude",
    effort: Some("high"),
    repo: Some("cormux"),
    outcome: TurnOutcome::Completed,
    input: 100,
    output: 50,
    cost: Some(0.5),
    tools: &[],
};

fn turn(spec: Turn) -> UsageEvent {
    UsageEvent::TurnEnded(Box::new(TurnRecord {
        thread_id: "t1".into(),
        workspace_id: None,
        repo: spec.repo.map(Into::into),
        thread_role: None,
        engine: spec.engine.into(),
        model: Some(spec.model.into()),
        effort: spec.effort.map(Into::into),
        outcome: spec.outcome,
        stop_reason: None,
        duration_ms: 60_000,
        first_output_ms: None,
        tokens: Some(TurnTokens {
            input: spec.input,
            output: spec.output,
            cache_read: 1_000,
            cache_write: 10,
            reasoning: 0,
        }),
        context_tokens: None,
        context_window: None,
        cost_usd: spec.cost,
        tool_calls: spec
            .tools
            .iter()
            .map(|(kind, n)| ((*kind).to_string(), *n))
            .collect::<BTreeMap<_, _>>(),
        skills: BTreeMap::new(),
        mcp_servers: BTreeMap::new(),
        permission_requests: 0,
        queued_next: false,
    }))
}

fn thread() -> UsageEvent {
    UsageEvent::ThreadCreated {
        thread_id: "t1".into(),
        workspace_id: "w1".into(),
        repo: None,
        workspace_kind: "lead".into(),
        engine: "claude".into(),
        model: None,
        effort: None,
        started_by: StartedVia::User,
    }
}

fn answered(wait_ms: u64) -> UsageEvent {
    UsageEvent::ApprovalAnswered {
        thread_id: "t1".into(),
        tool: "command".into(),
        decision: ApprovalOutcome::Approved,
        wait_ms: Some(wait_ms),
    }
}

fn names(slices: &[UsageSlice]) -> Vec<(&str, u32)> {
    slices.iter().map(|s| (s.name.as_str(), s.count)).collect()
}

#[test]
fn an_empty_log_has_no_days_for_all_time_and_zero_days_for_a_week() {
    let store = Store::in_memory().unwrap();
    let all = store.usage_dashboard(UsageRange::All, 0, NOW).unwrap();
    assert!(all.days.is_empty());
    assert_eq!(all.totals, UsageTotals::default());

    let week = store.usage_dashboard(UsageRange::Week, 0, NOW).unwrap();
    assert_eq!(week.days.len(), 7);
    assert!(week.days.iter().all(|day| day.turns == 0));
    assert_eq!(week.days[6].day_ms, (NOW - 15 * HOUR) as f64);
}

#[test]
fn turns_add_up_into_totals_days_and_splits() {
    let store = Store::in_memory().unwrap();
    let insert = |event: UsageEvent, at: i64| store.insert_usage_event(&event, at).unwrap();
    insert(thread(), NOW - 2 * HOUR);
    insert(
        turn(Turn {
            tools: &[("read", 3), ("edit", 1)],
            ..BASE
        }),
        NOW - HOUR,
    );
    insert(
        turn(Turn {
            model: "gpt-5.5",
            engine: "codex",
            effort: None,
            outcome: TurnOutcome::Failed,
            cost: None,
            tools: &[("read", 1), ("command", 2)],
            ..BASE
        }),
        NOW - 30 * HOUR,
    );
    insert(
        turn(Turn {
            repo: Some("site"),
            ..BASE
        }),
        NOW - 31 * HOUR,
    );
    // Outside the week.
    insert(turn(BASE), NOW - 10 * 24 * HOUR);
    insert(
        UsageEvent::AppQuit {
            uptime_ms: 9_000,
            focused_ms: 4_000,
        },
        NOW - 3 * HOUR,
    );
    insert(answered(3_000), NOW - HOUR);
    insert(answered(1_000), NOW - HOUR);
    insert(answered(10_000), NOW - HOUR);

    let week = store.usage_dashboard(UsageRange::Week, 0, NOW).unwrap();
    let totals = &week.totals;
    assert_eq!(totals.turns, 3);
    assert_eq!(totals.threads, 1);
    assert_eq!(totals.tokens, 450.0);
    assert_eq!(totals.cache_tokens, 3_030.0);
    assert_eq!(totals.cost_usd, 1.0);
    assert_eq!(totals.agent_ms, 180_000.0);
    assert_eq!(totals.focused_ms, 4_000.0);
    assert_eq!(totals.approvals, 3);
    assert_eq!(totals.median_approval_wait_ms, Some(3_000.0));

    assert_eq!(week.days.len(), 7);
    let turns: Vec<u32> = week.days.iter().map(|day| day.turns).collect();
    assert_eq!(turns, [0, 0, 0, 0, 0, 2, 1]);
    assert_eq!(week.days[5].tokens, 300.0);
    assert_eq!(week.days[5].cost_usd, 0.5);

    assert_eq!(names(&week.models), [("opus", 2), ("gpt-5.5", 1)]);
    assert_eq!(names(&week.engines), [("claude", 2), ("codex", 1)]);
    assert_eq!(names(&week.efforts), [("high", 2), ("default", 1)]);
    assert_eq!(names(&week.outcomes), [("completed", 2), ("failed", 1)]);
    assert_eq!(names(&week.repos), [("cormux", 2), ("site", 1)]);
    assert_eq!(
        names(&week.tools),
        [("read", 4), ("command", 2), ("edit", 1)]
    );
    assert_eq!(week.models[0].tokens, 300.0);

    let all = store.usage_dashboard(UsageRange::All, 0, NOW).unwrap();
    assert_eq!(all.totals.turns, 4);
    assert_eq!(all.days.len(), 11);
    assert_eq!(all.days[0].turns, 1);
}

#[test]
fn days_split_at_local_midnight() {
    let store = Store::in_memory().unwrap();
    // 23:30 UTC the day before: still that day in London, the next in Athens.
    store
        .insert_usage_event(&turn(BASE), NOW - 15 * HOUR - HOUR / 2)
        .unwrap();

    let utc = store.usage_dashboard(UsageRange::Week, 0, NOW).unwrap();
    assert_eq!(utc.days[5].turns, 1);

    let athens = store
        .usage_dashboard(UsageRange::Week, 2 * 60, NOW)
        .unwrap();
    assert_eq!(athens.days[6].turns, 1);
    // Athens's today started at 22:00 UTC yesterday.
    assert_eq!(athens.days[6].day_ms, (NOW - 17 * HOUR) as f64);
}

#[test]
fn repos_keep_only_the_busiest_few() {
    let store = Store::in_memory().unwrap();
    for (i, repo) in ["a", "b", "c", "d", "e", "f", "g", "h"].iter().enumerate() {
        for _ in 0..=i {
            store
                .insert_usage_event(
                    &turn(Turn {
                        repo: Some(repo),
                        ..BASE
                    }),
                    NOW - HOUR,
                )
                .unwrap();
        }
    }
    let week = store.usage_dashboard(UsageRange::Week, 0, NOW).unwrap();
    assert_eq!(week.repos.len(), 6);
    assert_eq!(week.repos[0].name, "h");
    assert_eq!(week.repos[5].name, "c");
}
