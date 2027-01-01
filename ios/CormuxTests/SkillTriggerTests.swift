@testable import Cormux
import XCTest

final class SkillTriggerTests: XCTestCase {
    private let skills = [
        Skill(name: "code-review", description: "Review the current diff"),
        Skill(name: "anthropic-skills:docs", description: "Editable docs"),
        Skill(name: "simplify", description: "Clean up code for review"),
    ]

    func testASlashAtTheStartOrAfterASpaceOpensThePicker() {
        XCTAssertEqual(SkillTrigger.at(end: "/")?.query, "")
        XCTAssertEqual(SkillTrigger.at(end: "/code")?.query, "code")
        XCTAssertEqual(SkillTrigger.at(end: "please /rev")?.query, "rev")
        XCTAssertEqual(SkillTrigger.at(end: "first line\n/si")?.query, "si")
    }

    func testPathsAndFinishedWordsDont() {
        XCTAssertNil(SkillTrigger.at(end: "src/app"))
        XCTAssertNil(SkillTrigger.at(end: "/usr/bin"))
        XCTAssertNil(SkillTrigger.at(end: "/code-review now"))
        XCTAssertNil(SkillTrigger.at(end: "no slash"))
    }

    func testPickingReplacesTheWordAndLeavesASpace() throws {
        let draft = "please /rev"
        let trigger = try XCTUnwrap(SkillTrigger.at(end: draft))
        XCTAssertEqual(trigger.replacing(in: draft, with: skills[0]), "please /code-review ")
    }

    func testNameMatchesComeBeforeMentions() throws {
        let review = try XCTUnwrap(SkillTrigger.at(end: "/review"))
        XCTAssertEqual(review.filter(skills).map(\.name), ["code-review", "simplify"])
        let docs = try XCTUnwrap(SkillTrigger.at(end: "/do"))
        XCTAssertEqual(docs.filter(skills).map(\.name), ["anthropic-skills:docs"])
        let all = try XCTUnwrap(SkillTrigger.at(end: "/"))
        XCTAssertEqual(all.filter(skills).count, 3)
    }

    func testAnAgentWithNoSkillsOpensNoPicker() throws {
        let trigger = try XCTUnwrap(SkillTrigger.at(end: "/x"))
        XCTAssertNil(SkillPicker.shown([], for: trigger))
        XCTAssertEqual(SkillPicker.shown(nil, for: trigger), .loading)
        XCTAssertEqual(SkillPicker.shown(skills, for: trigger), SkillPicker.Shown.none)
    }
}
