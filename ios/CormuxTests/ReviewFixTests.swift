import UIKit
import XCTest
@testable import Cormux

@MainActor
final class StaleApprovalTests: XCTestCase {
    /// A thread whose first read failed still folds streamed events. A snapshot that answers
    /// its card must reach the rows, not only the next full read.
    func testAnApprovalAnsweredBeforeTheThreadLoadsIsShownAnswered() throws {
        let store = ThreadStore(threadId: "t", client: nil)
        let card = try Fixture.parse(ApprovalPayload.self, #"{"title":"Use Bash","what":"ls","why":"Bash","okLabel":"Approve","noLabel":"Deny"}"#)
        store.receive(StreamedEvent(seq: 1, conversation: "c", event: .permission(id: "p1", card: card, autoApproved: false)))
        store.applyPending()
        XCTAssertFalse(store.loaded)
        guard case .approval(let before)? = store.items.first?.kind else { return XCTFail("expected a card") }
        XCTAssertEqual(before.state, .pending)

        let answered = try Fixture.parse(ApprovalRow.self, """
        {"id":"p1","threadId":"t","status":"approved","tool":"x","payload":
         {"title":"Use Bash","what":"ls","okLabel":"Approve","noLabel":"Deny","resolvedAtMs":5000}}
        """)
        store.approvalsChanged([answered])
        store.receive(StreamedEvent(seq: 2, conversation: "c", event: .messageChunk(role: "agent", text: "Done")))
        store.applyPending()
        guard case .approval(let after)? = store.items.first?.kind else { return XCTFail("expected a card") }
        XCTAssertEqual(after.state, .approved)
    }
}
