import XCTest
@testable import Cormux

final class DecodingTests: XCTestCase {
    func testSnapshotFromARealRunnerDecodes() throws {
        let snapshot = try Fixture.decode(Snapshot.self, "snapshot")
        XCTAssertGreaterThan(snapshot.version, 0)
        XCTAssertEqual(snapshot.remote.state, .listening)
        XCTAssertEqual(snapshot.remote.port, 47600)
        XCTAssertFalse(snapshot.persisted.threads.isEmpty)
        XCTAssertFalse(snapshot.persisted.repos.isEmpty)
        XCTAssertFalse(snapshot.workspaces.isEmpty)
        XCTAssertEqual(snapshot.settings.remoteBatteryFloor, 30)
        // Every thread's workspace is one the snapshot also lists as a row.
        let rows = Set(snapshot.persisted.workspaces.map(\.id))
        for thread in snapshot.persisted.threads {
            XCTAssertTrue(rows.contains(thread.workspaceId))
            XCTAssertNotEqual(thread.status, .unknown)
        }
        let approval = try XCTUnwrap(snapshot.persisted.approvals.first)
        XCTAssertNotEqual(approval.status, .unknown)
        XCTAssertFalse(approval.payload?.title.isEmpty ?? true)
    }

    func testHealthEnginesAndModelsDecode() throws {
        XCTAssertEqual(try Fixture.decode(Health.self, "health").app, "cormux")
        let engines = try Fixture.decode(LossyArray<EngineStatus>.self, "engines").elements
        XCTAssertTrue(engines.contains { $0.kind == "claude" })
        let models = try Fixture.decode(ThreadModels.self, "models-claude")
        XCTAssertFalse(models.options.isEmpty)
        XCTAssertTrue(models.options.contains { $0.id == models.current })
    }

    func testTranscriptPagesDecodeEveryRow() throws {
        for name in ["thread-events", "thread-events-tools"] {
            let raw = try JSONSerialization.jsonObject(with: Fixture.data(name)) as? [String: Any]
            let count = (raw?["events"] as? [Any])?.count ?? 0
            let page = try Fixture.decode(TranscriptPage.self, name)
            XCTAssertEqual(page.events.count, count, "\(name): a row was dropped")
            XCTAssertEqual(page.oldestSeq, page.events.first?.seq)
            XCTAssertEqual(page.newestSeq, page.events.last?.seq)
            for row in page.events {
                if case .other(let type) = row.event {
                    XCTFail("\(name): \(type) isn't a type this build reads")
                }
            }
        }
    }

    func testPermissionAndToolCallFieldsAreRead() throws {
        let page = try Fixture.decode(TranscriptPage.self, "thread-events")
        let permissions = page.events.compactMap { row -> (String, ApprovalPayload, Bool)? in
            if case .permission(let id, let card, let auto) = row.event { return (id, card, auto) }
            return nil
        }
        XCTAssertFalse(permissions.isEmpty)
        XCTAssertTrue(permissions.allSatisfy { !$0.0.isEmpty && !$0.1.title.isEmpty })
        let calls = page.events.compactMap { row -> ToolCall? in
            if case .toolCall(let call) = row.event { return call }
            return nil
        }
        XCTAssertFalse(calls.isEmpty)
        XCTAssertTrue(calls.allSatisfy { !$0.role.kind.isEmpty && $0.status != .unknown })
    }

    func testTheAlreadyDecidedErrorIsRead() throws {
        let body = try Fixture.decode(ApiErrorBody.self, "approval-already-decided")
        XCTAssertEqual(body.kind, "Approval")
    }

    func testSocketFramesFromARealTurnDecode() throws {
        let lines = String(decoding: try Fixture.data("ws-frames", "jsonl"), as: UTF8.self)
            .split(separator: "\n")
        XCTAssertFalse(lines.isEmpty)
        var kinds = Set<String>()
        for line in lines {
            switch try JSONDecoder().decode(ServerMessage.self, from: Data(line.utf8)) {
            case .hello: kinds.insert("hello")
            case .stateChanged: kinds.insert("stateChanged")
            case .threadEvent(_, let event):
                kinds.insert("threadEvent")
                if case .other(let type) = event.event { XCTFail("unread event type \(type)") }
            case .unknown(let type): XCTFail("unread frame type \(type)")
            default: break
            }
        }
        XCTAssertTrue(kinds.isSuperset(of: ["hello", "stateChanged", "threadEvent"]))
    }

    // MARK: Leniency: the Mac app will add to these.

    func testDeleteAsksFirstOnlyWhenTheMacSaysSo() throws {
        func asksFirst(_ json: String) throws -> Bool? {
            try Fixture.parse(TeardownPreview.self, json).dataLoss?.askFirst
        }
        XCTAssertEqual(try asksFirst(#"{"branch":"b","deleteBranchDefault":true,"dataLoss":{"askFirst":false,"warning":null}}"#), false)
        XCTAssertEqual(try asksFirst(#"{"branch":"b","deleteBranchDefault":false,"dataLoss":{"askFirst":true,"warning":"2 uncommitted"}}"#), true)
        // A Mac that doesn't say asks, as before.
        XCTAssertEqual(try asksFirst(#"{"branch":"b","deleteBranchDefault":true,"dataLoss":{}}"#), true)
    }

    func testUnknownFieldsAndEnumCasesAreTolerated() throws {
        let thread = try Fixture.parse(ThreadRow.self, """
        {"id":"t","workspaceId":"w","title":"T","role":"architect","engine":"gemini",
         "status":"hibernating","retired":false,"somethingNew":{"a":[1,2]}}
        """)
        XCTAssertEqual(thread.status, .unknown)
        XCTAssertEqual(thread.engine, "gemini")

        let remote = try Fixture.parse(RemoteStatus.self, #"{"state":"relayed","port":1,"power":{"onAc":true}}"#)
        XCTAssertEqual(remote.state, .unknown)
        XCTAssertTrue(remote.power.onAc)
        XCTAssertNil(remote.power.batteryPercent)
    }

    func testOneUnreadableRowDoesNotCostTheList() throws {
        let page = try Fixture.parse(TranscriptPage.self, """
        {"events":[
          {"seq":1,"atMs":1,"conversation":"first","event":{"type":"messageChunk","role":"user","text":"hi"}},
          {"seq":2,"atMs":2,"conversation":"first","event":{"type":"hologram","beam":true}},
          {"seq":"three"},
          {"seq":4,"atMs":4,"conversation":"first","event":{"type":"turnEnd","stop_reason":"end_turn","error":null}}
        ],"oldestSeq":1,"newestSeq":4,"hasOlder":false,"hasNewer":false}
        """)
        XCTAssertEqual(page.events.map(\.seq), [1, 2, 4])
        XCTAssertEqual(page.events[1].event, .other("hologram"))
    }

    func testUnknownSocketMessagesAndToolRolesAreKept() throws {
        if case .unknown(let type) = try Fixture.parse(ServerMessage.self, #"{"type":"presence","who":"x"}"#) {
            XCTAssertEqual(type, "presence")
        } else {
            XCTFail("expected an unknown message")
        }
        let event = try Fixture.parse(TranscriptEvent.self, """
        {"type":"toolCall","id":"c1","title":"Teleport","role":{"kind":"teleport","where":"moon"},
         "status":"beaming","locations":[],"detail":null}
        """)
        guard case .toolCall(let call) = event else { return XCTFail("expected a tool call") }
        XCTAssertEqual(call.role.kind, "teleport")
        XCTAssertEqual(call.status, .unknown)
    }

    func testPairingLinks() {
        let link = PairingLink(string: "cormux://pair?host=100.64.0.10&port=47600&code=abc123&name=Example-Mac")
        XCTAssertEqual(link?.endpoint, Endpoint(host: "100.64.0.10", port: 47600))
        XCTAssertEqual(link?.code, "abc123")
        XCTAssertEqual(link?.macName, "Example-Mac")
        XCTAssertEqual(PairingLink(string: "cormux://pair?host=mac.tail1.ts.net&code=x")?.endpoint.port, 47600)
        XCTAssertNil(PairingLink(string: "https://pair?host=1.2.3.4&code=x"))
        XCTAssertNil(PairingLink(string: "cormux://open?host=1.2.3.4&code=x"))
        XCTAssertNil(PairingLink(string: "cormux://pair?host=1.2.3.4"))
        XCTAssertNil(PairingLink(string: "cormux://pair?host=evil.com/path%3Fx&code=x"))
        XCTAssertNil(PairingLink(string: "cormux://pair?host=1.2.3.4&port=99999&code=x"))
        XCTAssertEqual(
            Endpoint(host: "100.64.0.10", port: 47600).url("/v1/ws", scheme: "ws")?.absoluteString,
            "ws://100.64.0.10:47600/v1/ws"
        )
    }
}
