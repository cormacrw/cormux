import Foundation

/// A part of a reply that renders as more than Markdown, ported from the desktop's
/// `src/lib/thread/reply/blocks`. Each parser returns nil for what it can't show honestly, and
/// the block then stays a code block.
enum ReplyBlock: Equatable {
    case diff(DiffBlock)
    case mermaid(String)
    case chart(ChartSpec)
    case json(OrderedJSON)
    case run(RunOutput)
    case math(String)
    case tasks([TaskDraft])
    /// HTML, CSS and JavaScript the agent wants run in the thread, not read as code.
    case htmlPreview(String)

    /// A top-level fence, tried in the desktop's `BLOCKS` order. `language` is the first word of
    /// the info string, lowercased; `''` is a fence without one.
    static func fenced(language: String, body: String) -> ReplyBlock? {
        switch language {
        case "diff", "patch": return .diff(DiffBlock.parse(body))
        case "mermaid": return .mermaid(body)
        case "chart": return ChartSpec.parse(body).map(ReplyBlock.chart)
        case "html-preview":
            return body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : .htmlPreview(body)
        case "json": return JSONTreeBlock.parse(body).map(ReplyBlock.json)
        case "", "text", "txt", "console", "log", "shell", "sh", "bash":
            return RunSummary.summarize(body).map { .run(RunOutput(summary: $0, output: body)) }
        case "math", "latex": return .math(body)
        default: return nil
        }
    }

    private static let displayMath = try! NSRegularExpression(pattern: #"^\s*\$\$([\s\S]+)\$\$\s*$"#)

    /// A paragraph that is all `$$…$$`.
    static func displayMath(paragraph: String) -> String? {
        let whole = paragraph as NSString
        guard let match = displayMath.firstMatch(in: paragraph, range: NSRange(location: 0, length: whole.length)) else {
            return nil
        }
        let tex = whole.substring(with: match.range(at: 1)).trimmingCharacters(in: .whitespacesAndNewlines)
        return tex.isEmpty ? nil : tex
    }
}

// MARK: - Chart

/// `chart.ts`: a chart an agent writes as a fenced `chart` block of JSON.
struct ChartSpec: Equatable {
    enum Kind: String { case bar, line }

    struct Series: Equatable {
        var name: String
        var values: [Double]
    }

    var type: Kind
    var title: String?
    var labels: [String]
    var series: [Series]

    /// The chart palette's length. Past it hues would repeat, so the rest aren't drawn.
    static let maxSeries = 5

    static func parse(_ source: String) -> ChartSpec? {
        guard let raw = OrderedJSON.parse(source), raw.isObject,
              let type = raw["type"]?.stringValue.flatMap(Kind.init(rawValue:)),
              let labels = raw["labels"]?.arrayValue, !labels.isEmpty,
              let series = raw["series"]?.arrayValue
        else { return nil }
        let names = labels.map(\.jsString)
        var drawn: [Series] = []
        for entry in series.prefix(maxSeries) {
            guard let values = entry["values"]?.arrayValue, values.count == names.count else { return nil }
            let numbers = values.compactMap(\.finiteNumber)
            guard numbers.count == values.count else { return nil }
            let name = entry["name"].map { $0 == .null ? "" : $0.jsString } ?? ""
            drawn.append(Series(name: name, values: numbers))
        }
        guard !drawn.isEmpty else { return nil }
        return ChartSpec(type: type, title: raw["title"]?.stringValue, labels: names, series: drawn)
    }

    /// A round top for the axis, and the gridlines under it. Bars start at zero.
    static func ticks(max: Double, count: Int = 4) -> [Double] {
        if max <= 0 { return [0, 1] }
        let rough = max / Double(count)
        let power = pow(10, floor(log10(rough)))
        let step = ([1, 2, 2.5, 5, 10].first { $0 * power >= rough } ?? 10) * power
        var ticks: [Double] = [0]
        while ticks.last! < max { ticks.append(Double(ticks.count) * step) }
        return ticks
    }
}

// MARK: - Diff

/// `diff.ts`.
struct DiffBlock: Equatable {
    struct Line: Equatable {
        enum Kind: String { case add, del, hunk, meta, context }
        var kind: Kind
        var text: String
    }

    /// The file, when the diff names one.
    var path: String?
    var added: Int
    var deleted: Int
    var lines: [Line]

    private static let meta = try! NSRegularExpression(pattern: #"^(\+\+\+|---|diff |index )"#)
    private static let target = try! NSRegularExpression(pattern: #"^\+\+\+ (?:b/)?(.+)$"#, options: [.anchorsMatchLines])

    static func kind(of text: String) -> Line.Kind {
        if meta.firstMatch(in: text, range: NSRange(location: 0, length: (text as NSString).length)) != nil { return .meta }
        if text.hasPrefix("@@") { return .hunk }
        if text.hasPrefix("+") { return .add }
        if text.hasPrefix("-") { return .del }
        return .context
    }

    static func parse(_ code: String) -> DiffBlock {
        let trimmed = code.hasSuffix("\n") ? String(code.dropLast()) : code
        let lines = trimmed.split(separator: "\n", omittingEmptySubsequences: false)
            .map { Line(kind: kind(of: String($0)), text: String($0)) }
        let whole = code as NSString
        let path = target.firstMatch(in: code, range: NSRange(location: 0, length: whole.length))
            .map { whole.substring(with: $0.range(at: 1)).trimmingCharacters(in: .whitespaces) }
        return DiffBlock(
            path: path.flatMap { $0.isEmpty || $0 == "/dev/null" ? nil : $0 },
            added: lines.filter { $0.kind == .add }.count,
            deleted: lines.filter { $0.kind == .del }.count,
            // The header's file names are already in the caption.
            lines: lines.filter { $0.kind != .meta }
        )
    }
}

// MARK: - Run

/// `run.ts`: what a test or build run came to, read from the summary lines common runners print.
struct RunSummary: Equatable {
    var passed = 0
    var failed = 0
    var skipped = 0
    /// Compiler or type errors, for a build rather than a test run.
    var errors = 0
    /// The names of what failed, as far as the output says.
    var failures: [String] = []

    static let maxFailures = 8

    var succeeded: Bool { failed == 0 && errors == 0 }

    /// `214 passed, 2 failed`.
    var label: String {
        let parts = [
            passed > 0 ? "\(passed) passed" : "",
            failed > 0 ? "\(failed) failed" : "",
            skipped > 0 ? "\(skipped) skipped" : "",
            errors > 0 ? "\(errors) \(errors == 1 ? "error" : "errors")" : "",
        ].filter { !$0.isEmpty }
        return parts.isEmpty ? "No tests ran" : parts.joined(separator: ", ")
    }

    private static func regex(_ pattern: String) -> NSRegularExpression { try! NSRegularExpression(pattern: pattern) }

    private static let ansi = regex(#"\u001b\[[0-9;]*m"#)
    private static let passedCount = regex(#"(\d+) passed"#)
    private static let failedCount = regex(#"(\d+) failed"#)
    private static let skippedCount = regex(#"(\d+) (?:skipped|ignored)"#)
    private static let vitest = regex(#"^\s*Tests:?\s+.*\d+ (?:passed|failed)"#)
    private static let cargo = regex(#"^test result: "#)
    private static let pytest = regex(#"^=+ .*\d+ (?:passed|failed).* =+$"#)
    private static let playwright = regex(#"^\s*\d+ (?:passed|failed|skipped)(?: \(.+\))?\s*$"#)
    private static let rustError = regex(#"^error(?:\[E\d+\])?: "#)
    private static let tsError = regex(#": error TS\d+:"#)
    private static let failureLines = [
        regex(#"^\s*(?:FAIL|FAILED)\s+(\S.*)$"#),
        regex(#"^\s*[×✗✕]\s+(\S.*)$"#),
        regex(#"^\s*\d+\)\s+(\S.*)$"#),
        regex(#"^test (\S+) \.\.\. FAILED$"#),
    ]

    private static func first(_ regex: NSRegularExpression, in line: String) -> NSTextCheckingResult? {
        regex.firstMatch(in: line, range: NSRange(location: 0, length: (line as NSString).length))
    }

    private static func count(_ regex: NSRegularExpression, in line: String) -> Int {
        guard let match = first(regex, in: line) else { return 0 }
        return Int((line as NSString).substring(with: match.range(at: 1))) ?? 0
    }

    /// Nil when the output isn't a run any of them would recognise.
    static func summarize(_ output: String) -> RunSummary? {
        var summary = RunSummary()
        var found = false
        let plain = ansi.stringByReplacingMatches(
            in: output, range: NSRange(location: 0, length: (output as NSString).length), withTemplate: ""
        )
        for sub in plain.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = String(sub)
            if first(vitest, in: line) != nil || first(cargo, in: line) != nil
                || first(pytest, in: line) != nil || first(playwright, in: line) != nil {
                summary.passed += count(passedCount, in: line)
                summary.failed += count(failedCount, in: line)
                summary.skipped += count(skippedCount, in: line)
                found = true
            }
            if first(rustError, in: line) != nil || first(tsError, in: line) != nil {
                summary.errors += 1
                found = true
            }
            for pattern in failureLines {
                guard let match = first(pattern, in: line) else { continue }
                let name = (line as NSString).substring(with: match.range(at: 1)).trimmingCharacters(in: .whitespaces)
                if name.isEmpty || summary.failures.contains(name) { continue }
                if summary.failures.count < maxFailures { summary.failures.append(name) }
                break
            }
        }
        return found ? summary : nil
    }
}

struct RunOutput: Equatable {
    var summary: RunSummary
    var output: String
}

// MARK: - JSON

/// `json.ts`: longer JSON shows as a tree. Shorter JSON reads fine as a code block.
enum JSONTreeBlock {
    static let minLines = 12

    static func parse(_ code: String) -> OrderedJSON? {
        guard code.split(separator: "\n", omittingEmptySubsequences: false).count >= minLines else { return nil }
        return OrderedJSON.parse(code)
    }
}

// MARK: - Tasks

/// `tasks.ts`: work an agent has scoped before creating it, as a JSON array inside
/// `<cormux-tasks>` tags.
struct TaskDraft: Equatable {
    enum Kind: String { case epic, task, subtask }

    var kind: Kind
    var title: String
    var description: String?
    /// Epics: the outcome this body of work exists to produce.
    var outcome: String?
    /// Epics: what is and is not part of the work.
    var scopeIn: [String] = []
    var scopeOut: [String] = []
    /// How anyone can tell this node is done.
    var acceptance: [String] = []
    var priority: String?
    var points: Double?
    var labels: [String] = []
    var status: String?
    /// The tracker's own reference (e.g. `ENG-123`), once the task exists.
    var ref: String?
    var url: String?
    var children: [TaskDraft] = []

    private static func string(_ value: OrderedJSON?) -> String? {
        guard let text = value?.stringValue?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
            return nil
        }
        return text
    }

    private static func strings(_ value: OrderedJSON?) -> [String] {
        (value?.arrayValue ?? []).compactMap { string($0) }
    }

    private static func normalize(_ raw: OrderedJSON, depth: Int) -> TaskDraft? {
        guard let title = string(raw["title"]) else { return nil }
        let kind = raw["kind"]?.stringValue.flatMap(Kind.init(rawValue:)) ?? (depth >= 2 ? .subtask : .task)
        var draft = TaskDraft(kind: kind, title: title)
        draft.description = string(raw["description"])
        draft.outcome = string(raw["outcome"])
        if let scope = raw["scope"], scope.isObject {
            draft.scopeIn = strings(scope["in"])
            draft.scopeOut = strings(scope["out"])
        }
        draft.acceptance = strings(raw["acceptance"])
        draft.priority = string(raw["priority"])
        if let points = raw["points"]?.finiteNumber, points > 0 { draft.points = points }
        draft.labels = strings(raw["labels"])
        draft.status = string(raw["status"])
        draft.ref = string(raw["ref"])
        draft.url = string(raw["url"])
        // The hierarchy is three levels deep; anything deeper is dropped rather than rendered
        // as an ever-narrower tree.
        if depth < 3, let children = raw["children"]?.arrayValue {
            draft.children = children.filter(\.isObject).compactMap { normalize($0, depth: depth + 1) }
        }
        return draft
    }

    static func parse(_ body: String) -> [TaskDraft]? {
        guard let entries = OrderedJSON.parse(body)?.arrayValue else { return nil }
        return entries.filter(\.isObject).compactMap { normalize($0, depth: 0) }
    }
}

/// Counts across a hierarchy, for the summary line over the rendered tree.
struct DraftRollup: Equatable {
    var epics = 0
    var tasks = 0
    var subtasks = 0
    /// Points on work nodes; epics are never estimated.
    var points: Double = 0
    /// Leaf work (no children) carrying no estimate.
    var unestimatedLeaves = 0

    init(_ drafts: [TaskDraft]) {
        func visit(_ draft: TaskDraft) {
            switch draft.kind {
            case .epic: epics += 1
            case .task: tasks += 1
            case .subtask: subtasks += 1
            }
            if draft.kind != .epic, let value = draft.points { points += value }
            if draft.kind != .epic, draft.children.isEmpty, draft.points == nil { unestimatedLeaves += 1 }
            draft.children.forEach(visit)
        }
        drafts.forEach(visit)
    }
}
