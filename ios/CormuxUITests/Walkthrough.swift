import XCTest

/// Drives the app against a real runner and saves a screenshot of each screen. These aren't
/// part of the unit tests: they need Cormux running on the Mac with the runner on, and they
/// start real agent turns. Run the `CormuxWalkthrough` scheme with, in the environment:
///
///     TEST_RUNNER_CORMUX_PAIR=host:port:token:name   a paired device's token
///     TEST_RUNNER_SHOTS=/some/folder                 where screenshots go (simulator only)
final class Walkthrough: XCTestCase {
    private var app: XCUIApplication!
    private var shots: String?

    override func setUpWithError() throws {
        continueAfterFailure = true
        let env = ProcessInfo.processInfo.environment
        guard let pair = env["CORMUX_PAIR"] else { throw XCTSkip("CORMUX_PAIR isn't set") }
        shots = env["SHOTS"]
        app = XCUIApplication()
        app.launchEnvironment["CORMUX_DEBUG_PAIR"] = pair
        if let theme = env["THEME"] { app.launchArguments += ["-theme", theme] }
        // The simulator has no face to show; FACEID=1 leaves the prompt on to look at it.
        if env["FACEID"] != "1" { app.launchArguments += ["-faceIDToApprove", "NO"] }
        // Asked of the app itself: not every simulator runtime follows the device appearance.
        if env["DARK"] == "1" { app.launchEnvironment["CORMUX_DEBUG_SCHEME"] = "dark" }
        app.launch()
    }

    private var suffix: String {
        ProcessInfo.processInfo.environment["DARK"] == "1" ? "dark" : "light"
    }

    private func shot(_ name: String) {
        Thread.sleep(forTimeInterval: 0.8)
        guard let shots else { return }
        let data = XCUIScreen.main.screenshot().pngRepresentation
        try? data.write(to: URL(fileURLWithPath: "\(shots)/\(name)-\(suffix).png"))
    }

    /// A row of the thread list, scrolled to if it is below the fold.
    private func row(containing text: String) -> XCUIElement {
        let found = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
        _ = app.navigationBars["Threads"].waitForExistence(timeout: 10)
        _ = app.buttons["New thread"].waitForExistence(timeout: 10)
        var tries = 0
        while !(found.exists && found.isHittable) && tries < 8 {
            Thread.sleep(forTimeInterval: 0.6)
            if found.exists && found.isHittable { break }
            app.swipeUp()
            tries += 1
        }
        return found
    }

    func testScreens() throws {
        XCTAssertTrue(app.navigationBars["Threads"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Working"].waitForExistence(timeout: 10) || app.buttons.firstMatch.exists)
        shot("01-threads")

        app.buttons["Settings"].tap()
        XCTAssertTrue(app.descendants(matching: .any).containing(NSPredicate(format: "label CONTAINS 'Connected'")).firstMatch.waitForExistence(timeout: 10))
        shot("02-settings")
        app.buttons.containing(NSPredicate(format: "label CONTAINS 'Theme'")).firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Theme"].waitForExistence(timeout: 5))
        shot("03-theme")
        app.navigationBars.buttons.firstMatch.tap()
        app.navigationBars.buttons.firstMatch.tap()

        app.buttons["New thread"].tap()
        XCTAssertTrue(app.navigationBars["New thread"].waitForExistence(timeout: 5))
        shot("04-new-thread")
        app.navigationBars.buttons.firstMatch.tap()
    }

    func testThreadWithApproval() throws {
        let approval = row(containing: "Wants your approval")
        XCTAssertTrue(approval.waitForExistence(timeout: 15))
        approval.tap()
        XCTAssertTrue(app.buttons["Approve"].waitForExistence(timeout: 10))
        shot("05-thread-approval")
        app.buttons["Thread actions"].tap()
        XCTAssertTrue(app.buttons["Copy branch name"].waitForExistence(timeout: 5))
        shot("06-thread-actions")
        app.buttons["Close"].tap()
        app.buttons["Deny"].firstMatch.tap()
        XCTAssertTrue(app.textFields["Reason (optional)"].waitForExistence(timeout: 5) || app.textViews.firstMatch.waitForExistence(timeout: 2))
        shot("07-deny-sheet")
        app.buttons["Cancel"].tap()
    }

    func testApprove() throws {
        let approval = row(containing: "Wants your approval")
        XCTAssertTrue(approval.waitForExistence(timeout: 15))
        approval.tap()
        XCTAssertTrue(app.buttons["Approve"].waitForExistence(timeout: 10))
        app.buttons["Approve"].tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Approved by you'")).firstMatch.waitForExistence(timeout: 10))
        shot("08-approved")
        // The agent carries on and finishes its turn.
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Worked for'")).element(boundBy: 0).waitForExistence(timeout: 60))
        Thread.sleep(forTimeInterval: 3)
        shot("09-after-approval")
    }

    func testQuestion() throws {
        let question = row(containing: "Asked you a question")
        XCTAssertTrue(question.waitForExistence(timeout: 15))
        question.tap()
        XCTAssertTrue(app.buttons["Answer"].waitForExistence(timeout: 10))
        shot("10-thread-question")
        app.buttons["Answer"].tap()
        let option = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", ProcessInfo.processInfo.environment["OPTION"] ?? "Payment date")).firstMatch
        XCTAssertTrue(option.waitForExistence(timeout: 5))
        option.tap()
        shot("11-question-sheet")
        if ProcessInfo.processInfo.environment["NOSEND"] == "1" { return }
        app.buttons["Send"].tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Answered'")).firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Worked for'")).element(boundBy: 0).waitForExistence(timeout: 60))
        Thread.sleep(forTimeInterval: 3)
        shot("12-after-answer")
    }

    func testDenyFromTheList() throws {
        let approval = row(containing: "Wants your approval")
        XCTAssertTrue(approval.waitForExistence(timeout: 15))
        approval.swipeRight()
        shot("13-swipe-actions")
        app.buttons["Deny"].tap()
        let reason = app.textFields["Reason (optional)"].exists ? app.textFields["Reason (optional)"] : app.textViews.firstMatch
        XCTAssertTrue(reason.waitForExistence(timeout: 5))
        reason.typeText("Not from the phone test")
        app.navigationBars.buttons["Deny"].tap()
        XCTAssertFalse(row(containing: "Wants your approval").waitForExistence(timeout: 6))
        shot("14-after-deny")
    }

    func testSendAMessageAndStop() throws {
        // The list no longer says which rows finished, so the thread is named.
        guard let name = ProcessInfo.processInfo.environment["THREAD"] else {
            throw XCTSkip("THREAD isn't set: the title of a thread that isn't working")
        }
        let thread = row(containing: name)
        XCTAssertTrue(thread.waitForExistence(timeout: 15))
        thread.tap()
        let field = app.textFields.containing(NSPredicate(format: "placeholderValue BEGINSWITH 'Message'")).firstMatch
        let box = field.exists ? field : app.textViews.firstMatch
        XCTAssertTrue(box.waitForExistence(timeout: 10))
        box.tap()
        box.typeText("Count slowly from 1 to 30, running `sleep 2` with Bash between each number.")
        shot("15-composer")
        app.buttons["Send"].tap()
        XCTAssertTrue(app.buttons["Stop the agent"].waitForExistence(timeout: 30))
        Thread.sleep(forTimeInterval: 6)
        shot("16-working")
        app.buttons["Stop the agent"].tap()
        XCTAssertTrue(app.buttons["Send"].waitForExistence(timeout: 30))
        Thread.sleep(forTimeInterval: 2)
        shot("17-stopped")
    }

    func testStartAThread() throws {
        XCTAssertTrue(app.buttons["New thread"].waitForExistence(timeout: 10))
        app.buttons["New thread"].tap()
        let field = app.textFields.firstMatch.exists ? app.textFields.firstMatch : app.textViews.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(ProcessInfo.processInfo.environment["GOAL"] ?? "Reply with a short Markdown sample: a heading, a table of three fruits and their colours, a numbered list and a fenced Swift code block. Touch no files.")
        shot("18-new-thread-filled")
        app.buttons["Start thread"].tap()
        XCTAssertTrue(app.buttons["Thread actions"].waitForExistence(timeout: 60))
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Worked for'")).element(boundBy: 0).waitForExistence(timeout: 120))
        Thread.sleep(forTimeInterval: 2)
        shot("19-new-thread-reply")
        app.swipeUp()
        shot("20-new-thread-reply-end")
    }

    func testOpenThread() throws {
        let name = try XCTUnwrap(ProcessInfo.processInfo.environment["THREAD"])
        let thread = row(containing: name)
        XCTAssertTrue(thread.waitForExistence(timeout: 15))
        thread.tap()
        XCTAssertTrue(app.buttons["Thread actions"].waitForExistence(timeout: 10))
        Thread.sleep(forTimeInterval: 4)
        shot(ProcessInfo.processInfo.environment["SHOT"] ?? "thread")
    }

    /// THREAD names a lead thread: its actions sheet, then Delete once merged ticked.
    func testDeleteOnceMerged() throws {
        let name = try XCTUnwrap(ProcessInfo.processInfo.environment["THREAD"])
        row(containing: name).tap()
        let actions = app.buttons["Thread actions"]
        XCTAssertTrue(actions.waitForExistence(timeout: 10))
        actions.tap()
        let toggle = app.switches.matching(NSPredicate(format: "label CONTAINS 'Delete once merged'")).firstMatch
        XCTAssertTrue(toggle.waitForExistence(timeout: 10))
        shot("24-delete-once-merged-off")
        toggle.switches.firstMatch.tap()
        XCTAssertTrue(NSPredicate(format: "value == '1'").evaluate(with: toggle) || toggle.waitForExistence(timeout: 2))
        Thread.sleep(forTimeInterval: 1.5)
        shot("25-delete-once-merged-on")
    }

    /// THREAD names a thread whose reply holds a recording.
    func testPlayARecording() throws {
        let name = try XCTUnwrap(ProcessInfo.processInfo.environment["THREAD"])
        row(containing: name).tap()
        XCTAssertTrue(app.buttons["Thread actions"].waitForExistence(timeout: 10))
        let play = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Play the recording'")).firstMatch
        if !play.waitForExistence(timeout: 10) { shot("23-video-missing"); print(app.debugDescription) }
        play.tap()
        Thread.sleep(forTimeInterval: 2.5)
        shot("23-video-playing")
    }

    /// Run with CORMUX_PAIR pointing at a port nothing listens on.
    func testMacUnreachable() throws {
        XCTAssertTrue(app.descendants(matching: .any).containing(NSPredicate(format: "label CONTAINS[c] 'reach'")).firstMatch.waitForExistence(timeout: 20))
        shot("24-unreachable")
        app.buttons["Settings"].tap()
        shot("25-unreachable-settings")
    }

    /// Run with CORMUX_PAIR holding a token the Mac doesn't know.
    func testNotPairedAnyMore() throws {
        XCTAssertTrue(app.descendants(matching: .any).containing(NSPredicate(format: "label CONTAINS[c] 'pair'")).firstMatch.waitForExistence(timeout: 20))
        Thread.sleep(forTimeInterval: 2)
        shot("26-not-paired")
    }

    /// Run with CORMUX_PAIR=none. LINK is a cormux://pair link, opened as the Camera app would.
    func testPairing() throws {
        XCTAssertTrue(app.buttons["Scan the code"].waitForExistence(timeout: 10))
        shot("27-pairing")
        app.buttons["Enter the details instead"].tap()
        XCTAssertTrue(app.navigationBars["Pair by hand"].waitForExistence(timeout: 5))
        shot("28-pair-by-hand")
        app.buttons["Cancel"].tap()
        let link = try XCTUnwrap(URL(string: try XCTUnwrap(ProcessInfo.processInfo.environment["LINK"])))
        XCUIDevice.shared.system.open(link)
        let open = app.alerts.buttons["Open"]
        if open.waitForExistence(timeout: 3) { open.tap() }
        XCTAssertTrue(app.navigationBars["Pair with this Mac?"].waitForExistence(timeout: 10))
        shot("29-pair-confirm")
        app.buttons["Pair"].tap()
        Thread.sleep(forTimeInterval: 3)
        shot("30-pair-wrong-code")
    }
}
