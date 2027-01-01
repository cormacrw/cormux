import UIKit
import WebKit

/// Draws mermaid diagrams and math with the bundled mermaid and KaTeX, in one web view kept out
/// of sight, and keeps a picture of each. A conversation is a plain stack of views, so a live
/// web view per block would keep every one of them running; a picture costs only its pixels.
///
/// The web view is a sandbox for agent text: the page is the app's own, the text goes in as a
/// string argument, mermaid runs in strict mode and KaTeX without `trust`, every network load
/// is blocked, and it can't navigate anywhere.
@MainActor
final class WebBlockRenderer: NSObject {
    static let shared = WebBlockRenderer()

    enum Kind: String { case mermaid, math }

    struct Request: Hashable {
        var kind: Kind
        var source: String
        var dark: Bool
        /// The width there is to draw in, in points. A diagram fills it; math is as wide as it is.
        var width: Int
        var fontSize: Int
        /// CSS colours: the card the picture sits on, and the text drawn on it.
        var background: String
        var color: String
    }

    enum Outcome {
        case drawn(UIImage)
        /// The block's source shows as code instead.
        case failed
    }

    /// Diagrams can't be taller than this; past it the picture is cut off rather than huge.
    private static let maxHeight: CGFloat = 4000

    private var webView: WKWebView?
    private var loading: Task<WKWebView?, Never>?
    private var tail: Task<Void, Never>?
    private var inFlight: [Request: Task<Outcome, Never>] = [:]
    private let pictures = CostCache<Request, UIImage>(countLimit: 80, costLimit: WebBlockRenderer.picturesCostLimit)
    private var failures: Set<Request> = []
    /// The size of every picture drawn, kept after the picture is let go, so a block drawn
    /// again holds its place at the height it will come out rather than growing into it.
    private let sizes = CostCache<Request, CGSize>(countLimit: 4000, costLimit: .max)
    private var pageLoaded: CheckedContinuation<Bool, Never>?

    /// How much picture memory is kept for blocks off screen. A picture is drawn at the
    /// screen's scale, so a tall diagram alone can be tens of megabytes.
    static let picturesCostLimit = 48 << 20

    private override init() {
        super.init()
        // Pictures can be drawn again; memory the system asks for back can't wait.
        NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.pictures.removeAll() }
        }
    }

    /// What a picture costs to keep: its pixels, decoded.
    static func cost(of image: UIImage) -> Int {
        let width = Int((image.size.width * image.scale).rounded(.up))
        let height = Int((image.size.height * image.scale).rounded(.up))
        return width * height * 4
    }

    /// Keeps a picture for when the block comes back on screen.
    func keep(_ image: UIImage, for request: Request) {
        pictures.set(image, for: request, cost: Self.cost(of: image))
        sizes.set(image.size, for: request)
    }

    /// How big the block's picture came out last time it was drawn, in points.
    func drawnSize(_ request: Request) -> CGSize? {
        sizes.value(for: request)
    }

    /// What's already drawn, so a block coming back on screen shows at once at its height.
    func cached(_ request: Request) -> Outcome? {
        if let image = pictures.value(for: request) { return .drawn(image) }
        return failures.contains(request) ? .failed : nil
    }

    /// One at a time, in the order asked: the web view only holds one block.
    func render(_ request: Request) async -> Outcome {
        if let known = cached(request) { return known }
        if let pending = inFlight[request] { return await pending.value }
        let previous = tail
        let task = Task { @MainActor in
            await previous?.value
            return await self.draw(request)
        }
        inFlight[request] = task
        tail = Task { _ = await task.value }
        let outcome = await task.value
        inFlight[request] = nil
        switch outcome {
        case .drawn(let image): keep(image, for: request)
        // Only the block's own failure is remembered; with no web view yet, the next ask tries again.
        case .failed: if webView != nil { failures.insert(request) }
        }
        return outcome
    }

    private func draw(_ request: Request) async -> Outcome {
        guard let webView = await readyWebView() else { return .failed }
        webView.frame = CGRect(x: 0, y: 0, width: CGFloat(request.width), height: 200)
        let options: [String: Any] = [
            "dark": request.dark,
            "width": request.width,
            "fontSize": request.fontSize,
            "background": request.background,
            "color": request.color,
        ]
        let result: Any?
        do {
            result = try await webView.callAsyncJavaScript(
                "return await window.cormuxRender(kind, source, options)",
                arguments: ["kind": request.kind.rawValue, "source": request.source, "options": options],
                contentWorld: .page
            )
        } catch {
            return .failed
        }
        guard let size = result as? [String: Any], size["ok"] as? Bool == true,
              let width = (size["width"] as? NSNumber)?.doubleValue,
              let height = (size["height"] as? NSNumber)?.doubleValue,
              width > 0, height > 0
        else { return .failed }

        let rect = CGRect(x: 0, y: 0, width: ceil(width), height: min(ceil(height), Self.maxHeight))
        webView.frame = CGRect(origin: .zero, size: CGSize(width: max(rect.width, CGFloat(request.width)), height: rect.height))
        let configuration = WKSnapshotConfiguration()
        configuration.rect = rect
        configuration.afterScreenUpdates = true
        guard let image = try? await webView.takeSnapshot(configuration: configuration) else { return .failed }
        return .drawn(image)
    }

    // MARK: The web view

    private func readyWebView() async -> WKWebView? {
        if let webView, webView.window != nil { return webView }
        if let loading { return await loading.value }
        let task = Task { @MainActor in await self.makeWebView() }
        loading = task
        let made = await task.value
        loading = nil
        webView = made
        return made
    }

    private func makeWebView() async -> WKWebView? {
        guard let page = Bundle.main.url(forResource: "web-blocks", withExtension: "html"),
              let folder = Bundle.main.resourceURL,
              let window = Self.hostWindow()
        else { return nil }

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        configuration.allowsInlineMediaPlayback = false
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        if let rules = await Self.blockNetworkRules() {
            configuration.userContentController.add(rules)
        } else {
            // Without the content blocker there is no guarantee agent text can't reach the
            // network, so nothing is drawn.
            return nil
        }

        let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 320, height: 200), configuration: configuration)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.backgroundColor = .clear
        view.scrollView.isScrollEnabled = false
        view.scrollView.contentInsetAdjustmentBehavior = .never
        view.isUserInteractionEnabled = false
        view.accessibilityElementsHidden = true
        view.navigationDelegate = self
        // WebKit only paints a view that is in a window. Behind the app's own views, it's in one
        // and out of sight.
        window.insertSubview(view, at: 0)

        let loaded = await withCheckedContinuation { continuation in
            pageLoaded = continuation
            view.loadFileURL(page, allowingReadAccessTo: folder)
        }
        guard loaded else {
            view.removeFromSuperview()
            return nil
        }
        return view
    }

    private static func hostWindow() -> UIWindow? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let windows = scenes.flatMap(\.windows)
        return windows.first(where: \.isKeyWindow) ?? windows.first
    }

    /// Every load but the app's own files is blocked.
    private static func blockNetworkRules() async -> WKContentRuleList? {
        let rules = """
        [
          {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^file:"}, "action": {"type": "ignore-previous-rules"}}
        ]
        """
        return try? await WKContentRuleListStore.default()
            .compileContentRuleList(forIdentifier: "cormux-web-blocks", encodedContentRuleList: rules)
    }

    private func finishLoading(_ loaded: Bool) {
        pageLoaded?.resume(returning: loaded)
        pageLoaded = nil
    }
}

extension WebBlockRenderer: WKNavigationDelegate {
    /// Only the page itself loads. A link or redirect in a diagram goes nowhere.
    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
        let page = Bundle.main.url(forResource: "web-blocks", withExtension: "html")
        guard navigationAction.targetFrame?.isMainFrame == true,
              navigationAction.navigationType == .other,
              navigationAction.request.url?.standardizedFileURL == page?.standardizedFileURL
        else { return .cancel }
        return .allow
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        finishLoading(true)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        finishLoading(false)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        finishLoading(false)
    }

    /// The page is made again for the next block.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        webView.removeFromSuperview()
        if self.webView === webView { self.webView = nil }
        finishLoading(false)
    }
}
