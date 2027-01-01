import XCTest
@testable import Cormux

final class ThreadListTests: XCTestCase {
    /// A snapshot in the Mac's shape with only what the list reads, built from a few facts.
    private func snapshot(
        threads: [(id: String, workspace: String, status: String, at: Double?)],
        needing: [String],
        pending: [(id: String, thread: String, question: Bool)] = [],
        lifecycles: [String: String] = [:],
        deleteWhenMerged: [String]? = nil,
        repoThumbnail: String? = nil,
        entities: [(thread: String, name: String, url: String)] = [],
        openedPr: (workspace: String, number: Int, url: String)? = nil
    ) throws -> Snapshot {
        let workspaces = Set(threads.map(\.workspace)).sorted()
        var repo: [String: Any] = ["id": "r1", "name": "atlas-web", "defaultBranch": "main"]
        if let repoThumbnail { repo["thumbnail"] = repoThumbnail }
        func json(_ value: Any) -> String {
            String(decoding: try! JSONSerialization.data(withJSONObject: value), as: UTF8.self)
        }
        let workspaceRows: [[String: Any]] = workspaces.map { ws in
            var row: [String: Any] = ["id": ws, "repoId": "r1", "name": "Name \(ws)", "branch": "b/\(ws)", "createdAtMs": 1]
            if let openedPr, openedPr.workspace == ws {
                row["prNumber"] = openedPr.number
                row["prHtmlUrl"] = openedPr.url
            }
            return row
        }
        let entityRows: [[String: Any]] = entities.enumerated().map { index, entity in
            ["id": index + 1, "threadId": entity.thread, "name": entity.name, "url": entity.url, "createdAt": "2027-01-01 00:00:00"]
        }
        let body: [String: Any] = [
            "version": 7,
            "settings": ["defaultRepo": "r1"],
            "remote": ["state": "listening", "port": 47600, "power": ["onAc": false, "keepingAwake": true, "batteryPercent": 64]],
            "workspaces": workspaces.map { ["id": $0, "repoId": "r1", "name": "Name \($0)", "branch": "b/\($0)", "status": lifecycles[$0] ?? "idle", "kind": "lead"] },
            "workspaceOwnThreads": workspaces.compactMap { ws in
                threads.first { $0.workspace == ws }.map { ["workspaceId": ws, "threadId": $0.id] }
            },
            "workspacesNeedingAttention": needing,
            "workspacePendingApprovals": [],
            "persisted": [
                "repos": [repo],
                "workspaces": workspaceRows,
                "entities": entityRows,
                "threads": threads.map { ["id": $0.id, "workspaceId": $0.workspace, "title": "Lead", "engine": "claude", "status": $0.status, "retired": false] },
                "threadActivity": threads.compactMap { thread in thread.at.map { ["threadId": thread.id, "atMs": $0] } },
                "approvals": pending.map { [
                    "id": $0.id, "threadId": $0.thread, "status": "pending", "tool": "execute",
                    "payload": [
                        "title": "Use Bash", "what": "ls", "okLabel": "Approve", "noLabel": "Deny",
                        "questions": $0.question ? [["question": "Which?", "options": [["label": "A"]]]] : [],
                    ] as [String: Any],
                ] as [String: Any] },
            ].merging(deleteWhenMerged.map { ["deleteWhenMerged": $0] } ?? [:]) { first, _ in first } as [String: Any],
        ]
        return try Fixture.parse(Snapshot.self, json(body))
    }

    func testReferencesAreTheThreadsAttachedLinksWithoutTheBranchPr() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("t1", "w1", "idle", 1), ("t2", "w2", "idle", 2)],
            needing: [],
            entities: [
                ("t1", "PR", "https://github.com/acme/app/pull/12/"),
                ("t1", "Ticket", "https://linear.app/acme/issue/LIN-4"),
                ("t1", "Broken", "not a url"),
                ("t2", "Spec", "https://www.notion.so/acme/spec"),
            ],
            openedPr: ("w1", 12, "https://github.com/acme/app/pull/12")
        ))
        // The branch's PR is already the sheet's PR row, and a reference the phone can't open is left out.
        XCTAssertEqual(home.thread("t1")?.references.map(\.name), ["Ticket"])
        XCTAssertEqual(home.thread("t1")?.references.first?.kind, .ticket)
        XCTAssertEqual(home.thread("t2")?.references.map(\.name), ["Spec"])
    }

    func testAReferenceIsKnownByItsUrlAsTheMacKnowsIt() {
        func look(_ url: String) -> (ThreadReference.Kind, String) { ThreadReference.look(URL(string: url)!) }
        XCTAssertTrue(look("https://github.com/acme/app/pull/3") == (.pullRequest, "acme/app"))
        XCTAssertTrue(look("https://github.com/acme/app/issues/9") == (.issue, "acme/app"))
        XCTAssertTrue(look("https://github.com/acme/app") == (.link, "acme/app"))
        XCTAssertTrue(look("https://gitlab.com/acme/app/-/merge_requests/2") == (.pullRequest, "gitlab.com"))
        XCTAssertTrue(look("https://acme.atlassian.net/browse/X-1") == (.ticket, "acme.atlassian.net"))
        XCTAssertTrue(look("https://jira.acme.dev/browse/X-1") == (.ticket, "jira.acme.dev"))
        XCTAssertTrue(look("https://confluence.acme.dev/page") == (.doc, "confluence.acme.dev"))
        XCTAssertTrue(look("https://docs.google.com/document/d/1") == (.doc, "docs.google.com"))
        XCTAssertTrue(look("https://www.example.com/post") == (.link, "example.com"))
    }

    func testDeleteOnceMergedIsReadFromTheMacAndOffersOnlyWhereItApplies() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("ticked", "w1", "idle", 1), ("unticked", "w2", "idle", 2)],
            needing: [],
            deleteWhenMerged: ["ticked"]
        ))
        XCTAssertEqual(home.thread("ticked")?.deleteWhenMerged, true)
        XCTAssertEqual(home.thread("unticked")?.deleteWhenMerged, false)
        XCTAssertEqual(home.thread("ticked")?.canDeleteWhenMerged, true)

        // A Mac from before the feature sends no list: nothing reads as ticked.
        let older = HomeModel(snapshot: try snapshot(threads: [("t", "w1", "idle", 1)], needing: []))
        XCTAssertEqual(older.thread("t")?.deleteWhenMerged, false)
    }

    func testARepoThumbnailPickedOnTheMacReachesItsThreads() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("t", "w1", "idle", 1)],
            needing: [],
            repoThumbnail: "repo-thumbnail-00ab.png"
        ))
        XCTAssertEqual(home.thread("t")?.repoThumbnail, "repo-thumbnail-00ab.png")
        XCTAssertEqual(home.repos.first?.thumbnail, "repo-thumbnail-00ab.png")

        // A Mac from before the feature, or a repo without one, shows the letter.
        let plain = HomeModel(snapshot: try snapshot(threads: [("t", "w1", "idle", 1)], needing: []))
        XCTAssertNil(plain.thread("t")?.repoThumbnail)
    }

    func testWaitingComesFirstMostRecentFirst() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [
                ("recent", "w1", "idle", 3000),
                ("working", "w2", "running", 2500),
                ("oldest", "w3", "idle", 1000),
                ("middle", "w4", "idle", 2000),
            ],
            needing: ["w1", "w3", "w4"]
        ))
        XCTAssertEqual(home.waiting.map(\.id), ["recent", "middle", "oldest"])
        XCTAssertEqual(home.working.map(\.id), ["working"])
        XCTAssertEqual(home.waiting.first?.need, .finished)
        XCTAssertNil(home.working.first?.need)
    }

    func testThreadsBeingDeletedLeaveTheListAtOnce() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("kept", "w1", "idle", 2), ("gone", "w2", "idle", 1), ("busy", "w3", "running", 3)],
            needing: ["w1", "w2"]
        ))
        let shown = home.excluding(["gone", "busy"])
        XCTAssertEqual(shown.waiting.map(\.id), ["kept"])
        XCTAssertEqual(shown.working.map(\.id), [])
        XCTAssertNil(shown.thread("gone"))
        XCTAssertEqual(home.excluding([]), home)
    }

    func testAWaitingThreadIsUnreadUntilItHasBeenOpenedSinceItMoved() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("moved", "w1", "idle", 3000), ("busy", "w2", "running", 9000)],
            needing: ["w1"]
        ))
        let moved = try XCTUnwrap(home.waiting.first)
        XCTAssertTrue(moved.isUnread(seenAtMs: 2000, baselineMs: 0))
        XCTAssertFalse(moved.isUnread(seenAtMs: 3000, baselineMs: 0))
        // Never opened here: unread only if it moved after the phone first read the list.
        XCTAssertTrue(moved.isUnread(seenAtMs: nil, baselineMs: 2500))
        XCTAssertFalse(moved.isUnread(seenAtMs: nil, baselineMs: 5000))
        // A working thread isn't waiting to be read.
        XCTAssertFalse(try XCTUnwrap(home.working.first).isUnread(seenAtMs: nil, baselineMs: 0))
    }

    func testTheListOnlyNamesAStateItsSectionsDont() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("done", "w1", "idle", 1), ("busy", "w2", "running", 2), ("asking", "w3", "running", 3)],
            needing: ["w1", "w3"],
            pending: [("a1", "asking", false)]
        ))
        XCTAssertNil(home.thread("done")?.listNote)
        XCTAssertNil(home.thread("busy")?.listNote)
        XCTAssertEqual(home.thread("asking")?.listNote, "Wants your approval")
    }

    func testTextComingBackAfterASendIsToldFromNewTyping() {
        XCTAssertTrue(Composer.isEcho("Please check the tests", of: "Please check the tests"))
        XCTAssertTrue(Composer.isEcho("Please check the test's", of: "Please check the tests"))
        XCTAssertFalse(Composer.isEcho("A", of: "Please check the tests"))
        XCTAssertFalse(Composer.isEcho("And then", of: "Please check the tests"))
        // A short message back with a capital the keyboard added.
        XCTAssertTrue(Composer.isEcho("Ok", of: "ok"))
        XCTAssertTrue(Composer.isEcho("ok.", of: "ok"))
        // Only the last word back, as typed or as corrected.
        XCTAssertTrue(Composer.isEcho("tests", of: "Please check the tests"))
        XCTAssertTrue(Composer.isEcho("Tests", of: "Please check the tets"))
        XCTAssertTrue(Composer.isEcho("line", of: "wrap onto a second line"))
        XCTAssertFalse(Composer.isEcho("thanks", of: "Please check the tests"))
        XCTAssertFalse(Composer.isEcho("t", of: "Please check the tests"))
    }

    func testSnoozedThreadsLeaveTheListUntilTheirTimeIsUp() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("a", "w1", "idle", 3), ("b", "w2", "idle", 2), ("c", "w3", "idle", 1)],
            needing: ["w1", "w2", "w3"]
        ))
        let until: [String: Double] = ["a": 9000, "c": 5000, "b": 1000]
        let split = Snooze.split(home.waiting, until: until, nowMs: 2000)
        // b's snooze ran out; the others come back soonest first.
        XCTAssertEqual(split.awake.map(\.id), ["b"])
        XCTAssertEqual(split.snoozed.map(\.id), ["c", "a"])
        XCTAssertEqual(Snooze.durationMs, 3 * 60 * 60 * 1000)
    }

    func testTheMacDecidesWhichWorkspacesNeedTheUser() throws {
        // Idle, but the Mac doesn't list its workspace: it isn't put with the waiting ones.
        let home = HomeModel(snapshot: try snapshot(
            threads: [("a", "w1", "idle", 1), ("b", "w2", "idle", 2)],
            needing: ["w2"]
        ))
        XCTAssertEqual(home.waiting.map(\.id), ["b"])
        XCTAssertEqual(home.working.map(\.id), ["a"])
    }

    func testAnApprovalMakesAWorkingThreadWait() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("t1", "w1", "running", 10), ("t2", "w2", "running", 5)],
            needing: ["w1", "w2"],
            pending: [("a1", "t1", false), ("q1", "t2", true)]
        ))
        XCTAssertEqual(home.waiting.map(\.id), ["t1", "t2"])
        guard case .approval(let approval)? = home.waiting[0].need,
              case .question(let question)? = home.waiting[1].need
        else { return XCTFail("expected an approval then a question") }
        XCTAssertEqual(question.id, "q1")
        XCTAssertEqual(approval.id, "a1")
        XCTAssertEqual(home.waiting[0].stateText, "Wants your approval")
        XCTAssertEqual(home.approvalsByThread["t1"]?.map(\.id), ["a1"])
    }

    func testInAWorkspaceWithTwoThreadsOnlyTheOneThatStoppedWaits() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("lead", "w1", "running", 10), ("helper", "w1", "idle", 5)],
            needing: ["w1"]
        ))
        XCTAssertEqual(home.waiting.map(\.id), ["helper"])
        XCTAssertEqual(home.working.map(\.id), ["lead"])
        // The workspace's own thread goes by the workspace's name; another by its own title.
        XCTAssertEqual(home.working.first?.title, "Name w1")
        XCTAssertEqual(home.waiting.first?.title, "Lead")
    }

    func testAFailedSetupAndAPauseAreNamed() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("f", "w1", "idle", 1), ("p", "w2", "paused", 2)],
            needing: ["w1", "w2"],
            lifecycles: ["w1": "provisioningFailed", "w2": "paused"]
        ))
        XCTAssertEqual(home.waiting.map(\.need), [.paused, .setupFailed])
    }

    func testSearchFiltersBothSections() throws {
        let home = HomeModel(snapshot: try snapshot(
            threads: [("a", "alpha", "idle", 1), ("b", "beta", "running", 2)],
            needing: ["alpha"]
        ))
        XCTAssertEqual(home.matching("ALPHA").all.map(\.id), ["a"])
        XCTAssertEqual(home.matching("atlas").all.count, 2)
        XCTAssertEqual(home.matching("  ").all.count, 2)
    }

    func testTheRealSnapshotListsEveryLiveThreadOnce() throws {
        let snapshot = try Fixture.decode(Snapshot.self, "snapshot")
        let home = HomeModel(snapshot: snapshot)
        let live = Set(snapshot.workspaces.map(\.id))
        let expected = snapshot.persisted.threads.filter { live.contains($0.workspaceId) && $0.retired != true }
        XCTAssertEqual(Set(home.all.map(\.id)), Set(expected.map(\.id)))
        XCTAssertEqual(home.all.count, expected.count)
        XCTAssertEqual(home.waiting.map(\.lastActivityMs), home.waiting.map(\.lastActivityMs).sorted { ($0 ?? 0) > ($1 ?? 0) })
        XCTAssertTrue(home.all.allSatisfy { $0.repoName == "todo-example" && !$0.branch.isEmpty })
        XCTAssertEqual(home.power.batteryPercent != nil, true)
    }

    func testWaitLabels() {
        let now = Date(timeIntervalSince1970: 100_000)
        XCTAssertEqual(WaitLabel.since(100_000_000 - 20_000, now: now), "now")
        XCTAssertEqual(WaitLabel.since(100_000_000 - 24 * 60_000, now: now), "24 min")
        XCTAssertEqual(WaitLabel.since(100_000_000 - 3 * 3_600_000, now: now), "3 hr")
        XCTAssertEqual(WaitLabel.since(nil, now: now), "")
    }

    private func pr(_ num: Int, head: String, repo: String = "r1", draft: Bool = false, review: String = "required") throws -> PrRow {
        let json = """
        {"id":"acme/app#\(num)","repoId":"\(repo)","number":\(num),"title":"T","payload":{"num":\(num),"title":"T",
        "author":"you","head":"\(head)","base":"main","updatedAt":"","checks":"pass","review":"\(review)","files":1,
        "isDraft":\(draft),"htmlUrl":"https://github.com/acme/app/pull/\(num)","repoFullName":"acme/app","repoId":null}}
        """
        return try Fixture.parse(PrRow.self, json)
    }

    func testAThreadsPrIsTheOneItsBranchHeads() throws {
        let synced = [try pr(57, head: "feat/x"), try pr(58, head: "feat/x", repo: "r2")]
        let found = try XCTUnwrap(ThreadPr.find(repoId: "r1", branch: "feat/x", opened: nil, synced: synced))
        XCTAssertEqual(found.number, 57)
        XCTAssertEqual(found.state, .open)
        XCTAssertEqual(found.url?.absoluteString, "https://github.com/acme/app/pull/57")
        XCTAssertNil(ThreadPr.find(repoId: "r1", branch: "feat/y", opened: nil, synced: synced))
    }

    func testTheOpenedPrWinsAndKeepsItsLinkBeforeItSyncs() throws {
        let synced = [try pr(57, head: "feat/x"), try pr(60, head: "other", draft: true)]
        let draft = try XCTUnwrap(ThreadPr.find(repoId: "r1", branch: "feat/x", opened: (60, nil), synced: synced))
        XCTAssertEqual(draft.number, 60)
        XCTAssertEqual(draft.state, .draft)
        let unsynced = try XCTUnwrap(ThreadPr.find(
            repoId: "r1", branch: "feat/x", opened: (61, "https://github.com/acme/app/pull/61"), synced: synced
        ))
        XCTAssertEqual(unsynced.state, .open)
        XCTAssertEqual(unsynced.url?.absoluteString, "https://github.com/acme/app/pull/61")
    }

    func testAnApprovedPrSaysSo() throws {
        let found = ThreadPr.find(repoId: "r1", branch: "feat/x", opened: nil, synced: [try pr(57, head: "feat/x", review: "approved")])
        XCTAssertEqual(found?.state, .approved)
        XCTAssertEqual(found?.label, "PR #57 approved")
    }
}
