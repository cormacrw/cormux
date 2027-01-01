#if DEBUG
import SwiftUI

/// Every reply block, for looking at them without a Mac: `CORMUX_DEBUG_GALLERY=all` in a debug
/// build's launch environment opens this instead of the app, and a sample's name (`chart`,
/// `mermaid`, …) opens just that one. `accent` shows what the accent colours in a conversation;
/// `-accent violet` as a launch argument picks one.
struct BlockGallery: View {
    let only: String
    @Environment(\.theme) private var theme

    private var samples: [(name: String, text: String)] {
        only == "all" ? Self.samples : Self.samples.filter { $0.name == only }
    }

    var body: some View {
        switch only {
        case "accent": AccentSample()
        default: blocks
        }
    }

    private var blocks: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 28) {
                    ForEach(samples, id: \.name) { sample in
                        VStack(alignment: .leading, spacing: 10) {
                            Text(sample.name.uppercased())
                                .font(.caption.weight(.bold))
                                .foregroundStyle(theme.secondary)
                            ReplyView(text: sample.text)
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .background(theme.page)
            .navigationTitle("Reply blocks")
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private struct AccentSample: View {
        @Environment(\.theme) private var theme

        var body: some View {
            NavigationStack {
                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        UserBubble(text: "Can you make the iPhone app use the same accent as the Mac?")
                        ReplyView(text: "Done. The colours come from [appearance-tokens.ts](https://example.com), and a test keeps the two in step.")
                        HStack {
                            Button("Approve") {}.buttonStyle(.borderedProminent).tint(theme.fill).foregroundStyle(theme.onFill)
                            Button("Deny") {}.buttonStyle(.bordered)
                            Spacer()
                            Image(systemName: "arrow.up")
                                .font(.body.weight(.semibold))
                                .foregroundStyle(theme.onFill)
                                .frame(width: 34, height: 34)
                                .background(theme.fill, in: Circle())
                        }
                    }
                    .padding(16)
                }
                .background(theme.page.ignoresSafeArea())
                .navigationTitle(theme.name)
                .navigationBarTitleDisplayMode(.inline)
            }
        }
    }

    static let samples: [(name: String, text: String)] = [
        ("chart", """
        ```chart
        {"type":"bar","title":"Bundle size (kB)","labels":["app","vendor","css"],"series":[{"name":"Before","values":[420,880,60]},{"name":"After","values":[390,610,55]}]}
        ```

        ```chart
        {"type":"line","title":"Latency (ms)","labels":["Mon","Tue","Wed","Thu","Fri","Sat","Sun"],"series":[{"name":"p50","values":[42,40,45,39,38,41,37]},{"name":"p95","values":[120,110,150,98,101,130,95]},{"name":"p99","values":[300,280,410,260,250,320,240]}]}
        ```

        ```chart
        {"type":"bar","title":"Five series","labels":["Q1","Q2","Q3"],"series":[{"name":"A","values":[1,2,3]},{"name":"B","values":[2,3,4]},{"name":"C","values":[3,4,5]},{"name":"D","values":[4,5,6]},{"name":"E","values":[5,6,7]}]}
        ```

        Not drawable, so it stays code:

        ```chart
        {"type":"bar","labels":["a","b"],"series":[{"name":"bad","values":[1]}]}
        ```
        """),
        ("mermaid", """
        ```mermaid
        flowchart LR
          A[Agent reply] --> B{Has fence?}
          B -- mermaid --> C[Diagram]
          B -- chart --> D[Chart]
          B -- no --> E[Markdown]
        ```

        ```mermaid
        sequenceDiagram
          participant Phone
          participant Runner
          Phone->>Runner: subscribe(thread)
          Runner-->>Phone: snapshot
          Runner-->>Phone: delta
        ```

        ```mermaid
        pie title Reply blocks
          "Markdown" : 60
          "Media" : 25
          "Diagrams" : 15
        ```

        A broken diagram stays code:

        ```mermaid
        flowchart LR
          A -->
        ```
        """),
        ("mermaid-more", """
        ```mermaid
        stateDiagram-v2
          [*] --> Idle
          Idle --> Running: send
          Running --> Blocked: approval
          Blocked --> Running: approve
          Running --> Idle: done
        ```

        ```mermaid
        gantt
          title Rollout
          dateFormat YYYY-MM-DD
          section iOS
          Mermaid :a1, 2027-01-01, 5d
          Charts  :after a1, 4d
        ```

        ```mermaid
        classDiagram
          class ReplySegment
          ReplySegment <|-- Markdown
          ReplySegment <|-- Media
        ```

        ```mermaid
        erDiagram
          THREAD ||--o{ MESSAGE : has
          MESSAGE ||--o{ MEDIA : references
        ```
        """),
        ("html", """
        Two buttons, as a fragment on the thread:

        ```html-preview
        <style>.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}.pill{padding:6px 14px;border-radius:999px;background:#4f46e5;color:#fff;border:0;font:600 15px -apple-system;box-shadow:0 2px 8px rgba(79,70,229,.5)}.ghost{background:transparent;color:inherit;box-shadow:inset 0 0 0 1px currentColor}</style>
        <div class="row"><button class="pill" onclick="this.textContent='Saved'">Save changes</button><button class="pill ghost">Cancel</button></div>
        ```

        A card, as a whole document:

        ```html-preview
        <!doctype html><html><head><style>body{margin:0;font-family:-apple-system;padding:20px;background:#f8fafc}.card{padding:18px;border-radius:14px;background:#fff;box-shadow:0 4px 20px rgba(0,0,0,.08)}h3{margin:0 0 6px}p{margin:0 0 14px;color:#64748b;font-size:14px}button{padding:8px 14px;border:0;border-radius:8px;background:#0f172a;color:#fff;font-weight:600}</style></head><body><div class="card"><h3>Upgrade to Pro</h3><p>Unlimited threads and priority support.</p><button onclick="this.textContent='Thanks!'">Upgrade</button></div></body></html>
        ```

        A plain html fence stays code:

        ```html
        <b>not run</b>
        ```
        """),
        ("math", """
        ```math
        \\int_0^\\infty e^{-x^2}\\,dx = \\frac{\\sqrt{\\pi}}{2}
        ```

        ```latex
        \\sum_{n=1}^{\\infty} \\frac{1}{n^2} = \\frac{\\pi^2}{6}
        ```

        $$E = mc^2$$

        ```math
        \\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix} \\begin{pmatrix} x \\\\ y \\end{pmatrix} = \\begin{pmatrix} ax + by \\\\ cx + dy \\end{pmatrix} \\quad \\text{and a long tail that scrolls} \\quad \\sum_{i=0}^{n} i = \\frac{n(n+1)}{2}
        ```
        """),
        ("diff", """
        ```diff
        diff --git a/ios/Cormux/Views/ReplyView.swift b/ios/Cormux/Views/ReplyView.swift
        --- a/ios/Cormux/Views/ReplyView.swift
        +++ b/ios/Cormux/Views/ReplyView.swift
        @@ -18,6 +18,8 @@ struct ReplyView: View {
             var body: some View {
        -        Markdown(markdown)
        +        ForEach(blocks) { block in
        +            BlockView(block)
        +        }
             }
         }
        ```

        ```patch
        -Old title
        +New title
        ```
        """),
        ("json", """
        ```json
        {
          "thread": "feat/ios-visualization-testing",
          "engine": "claude",
          "status": "running",
          "blocks": ["markdown", "media", "mermaid", "chart", "math", "diff"],
          "media": {
            "images": 3,
            "videos": 3
          },
          "nested": { "deep": { "deeper": { "deepest": true } } },
          "nullValue": null,
          "number": 3.14
        }
        ```

        Short JSON stays code:

        ```json
        { "short": true }
        ```
        """),
        ("run", """
        ```console
         ✓ src/lib/thread/reply/parse.test.ts (24)
         × src/lib/thread/reply/blocks/chart.test.ts > rejects NaN
         Tests  2 failed | 214 passed (216)
        ```

        ```text
        running 12 tests
        test runner::snapshot::delta ... FAILED
        test result: FAILED. 11 passed; 1 failed; 0 ignored
        ```

        ```
        === 12 passed in 1.20s ===
        ```

        ```sh
        error[E0382]: borrow of moved value: `reply`
        ```
        """),
    ]
}
#endif
