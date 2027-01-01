import SwiftUI
import UIKit
import WebKit

/// An `html-preview` block, run live in the reply the way the desktop's `HtmlPreviewBlock.svelte`
/// runs it: a fragment on the thread itself in the reply's type, a whole page on white with an
/// edge. Long-press it to copy the code or read it.
///
/// Unlike a diagram it can't be a picture, since the point is to use it, so each preview is its
/// own web view. One is only kept while the preview is near the screen; off it, the preview
/// holds its place at its last height.
struct HtmlPreviewView: View {
    let source: String
    @Environment(\.theme) private var theme
    @Environment(\.colorScheme) private var colorScheme
    @ScaledMetric(relativeTo: .body) private var bodySize: CGFloat = 17
    @State private var height: CGFloat
    @State private var near = false
    @State private var showCode = false

    static let minHeight: CGFloat = 24
    /// Taller content scrolls inside its view.
    static let maxHeight: CGFloat = 720

    init(source: String) {
        self.source = source
        _height = State(initialValue: HtmlPreviewHeights.shared[source] ?? Self.minHeight * 2)
    }

    private var page: (html: String, fragment: Bool) {
        let traits = UITraitCollection(userInterfaceStyle: colorScheme == .dark ? .dark : .light)
        return HtmlPreviewDocument.page(source, style: .init(
            dark: colorScheme == .dark,
            fontSize: Int(bodySize.rounded()),
            color: WebBlockView.css(UIColor.label.resolvedColor(with: traits))
        ))
    }

    var body: some View {
        let page = page
        VStack(alignment: .leading, spacing: 0) {
            if showCode {
                CodeFallback(language: "html", source: source)
            }
            // Kept while the code shows, so switching back doesn't restart its scripts.
            Group {
                if near {
                    HtmlPreviewWebView(html: page.html, fragment: page.fragment) { reported in
                        let fitted = min(Self.maxHeight, max(Self.minHeight, reported))
                        height = fitted
                        HtmlPreviewHeights.shared[source] = fitted
                    }
                } else {
                    Color.clear
                }
            }
            .frame(height: showCode ? 0 : height)
            .opacity(showCode ? 0 : 1)
            // A fragment's page reaches past the column so its text lines up with the prose.
            .padding(.horizontal, page.fragment ? -CGFloat(HtmlPreviewDocument.bleed) : 0)
            .background {
                if !page.fragment && !showCode {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).fill(.white)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: page.fragment ? 0 : 12, style: .continuous))
            .overlay {
                if !page.fragment && !showCode {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(Color.primary.opacity(0.12), lineWidth: 1)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: 12, style: .continuous))
        .contextMenu {
            Button {
                UIPasteboard.general.string = source
            } label: {
                Label("Copy Code", systemImage: "doc.on.doc")
            }
            Button {
                showCode.toggle()
            } label: {
                if showCode {
                    Label("Show Preview", systemImage: "eye")
                } else {
                    Label("Show Code", systemImage: "chevron.left.forwardslash.chevron.right")
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("HTML preview")
        .accessibilityAction(named: "Copy Code") { UIPasteboard.general.string = source }
        .accessibilityAction(named: showCode ? "Show Preview" : "Show Code") { showCode.toggle() }
        .onGeometryChange(for: Bool.self) { proxy in
            // Within a screen's height above or below what is showing.
            let frame = proxy.frame(in: .global)
            let screen = UIScreen.main.bounds
            return frame.maxY > -screen.height && frame.minY < screen.height * 2
        } action: { near = $0 }
    }
}

/// The last height each preview fitted to, so one coming back on screen doesn't jump.
@MainActor
final class HtmlPreviewHeights {
    static let shared = HtmlPreviewHeights()
    private let cache = NSCache<NSString, NSNumber>()

    private init() { cache.countLimit = 100 }

    subscript(source: String) -> CGFloat? {
        get { (cache.object(forKey: source as NSString)?.doubleValue).map { CGFloat($0) } }
        set {
            if let newValue { cache.setObject(NSNumber(value: Double(newValue)), forKey: source as NSString) }
        }
    }
}

/// The web view itself. The document is served by the view's own scheme handler with the
/// preview's CSP, so its scripts run sandboxed with no origin, away from the app and its files.
/// Its height is measured by a script in the app's own content world, which the page can't see
/// or imitate.
struct HtmlPreviewWebView: UIViewRepresentable {
    let html: String
    let fragment: Bool
    let onHeight: (CGFloat) -> Void

    static let scheme = "cormux-preview"
    static let url = URL(string: "\(scheme)://localhost/preview")!
    private static let heightMessage = "cormuxPreviewHeight"

    // A page without a viewport would be laid out 980 points wide and shrunk to fit. Long-press
    // is the preview's menu, so WebKit's text selection and callout are off, except in fields.
    private static let measure = """
    (() => {
      const style = document.createElement('style');
      style.textContent = 'html{-webkit-touch-callout:none}'
        + ':not(input,textarea,[contenteditable],[contenteditable] *){-webkit-user-select:none;user-select:none}';
      (document.head || document.documentElement).appendChild(style);
      if (!document.querySelector('meta[name=viewport]')) {
        const meta = document.createElement('meta');
        meta.name = 'viewport';
        meta.content = 'width=device-width, initial-scale=1';
        (document.head || document.documentElement).appendChild(meta);
      }
      const send = () => {
        const height = Math.ceil(document.documentElement.getBoundingClientRect().height);
        if (height) window.webkit.messageHandlers.\(heightMessage).postMessage(height);
      };
      new ResizeObserver(send).observe(document.documentElement);
      addEventListener('load', send);
      send();
    })();
    """

    func makeCoordinator() -> Coordinator { Coordinator(onHeight: onHeight) }

    func makeUIView(context: Context) -> WKWebView {
        let coordinator = context.coordinator
        coordinator.handler.html = html

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        configuration.allowsInlineMediaPlayback = true
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.setURLSchemeHandler(coordinator.handler, forURLScheme: Self.scheme)
        let content = configuration.userContentController
        content.add(coordinator, contentWorld: .defaultClient, name: Self.heightMessage)
        content.addUserScript(WKUserScript(
            source: Self.measure, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: .defaultClient
        ))

        let view = WKWebView(frame: .zero, configuration: configuration)
        view.isOpaque = !fragment
        view.backgroundColor = fragment ? .clear : .white
        view.scrollView.backgroundColor = .clear
        view.scrollView.isScrollEnabled = false
        view.scrollView.bounces = false
        view.scrollView.contentInsetAdjustmentBehavior = .never
        // Long-press belongs to the preview's menu, not WebKit's link previews.
        view.allowsLinkPreview = false
        view.navigationDelegate = coordinator
        view.load(URLRequest(url: Self.url))
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        context.coordinator.onHeight = onHeight
        guard context.coordinator.handler.html != html else { return }
        context.coordinator.handler.html = html
        view.isOpaque = !fragment
        view.backgroundColor = fragment ? .clear : .white
        view.load(URLRequest(url: Self.url))
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        view.stopLoading()
        view.configuration.userContentController.removeAllScriptMessageHandlers()
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
        let handler = PreviewSchemeHandler()
        var onHeight: (CGFloat) -> Void

        init(onHeight: @escaping (CGFloat) -> Void) { self.onHeight = onHeight }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard let height = (message.body as? NSNumber)?.doubleValue, height.isFinite, height > 0 else { return }
            onHeight(CGFloat(height))
            (message.webView?.scrollView).map { $0.isScrollEnabled = CGFloat(height) > HtmlPreviewView.maxHeight }
        }

        /// The page itself loads, and frames it has. A tapped web link opens in Safari, the way
        /// links in a reply do; the preview never navigates away.
        func webView(
            _ webView: WKWebView,
            decidePolicyFor action: WKNavigationAction
        ) async -> WKNavigationActionPolicy {
            guard action.targetFrame?.isMainFrame ?? true else { return .allow }
            let url = action.request.url
            if url == HtmlPreviewWebView.url, action.navigationType == .other || action.navigationType == .reload {
                return .allow
            }
            if action.navigationType == .linkActivated, let url, url.scheme?.lowercased() == "https" {
                await UIApplication.shared.open(url)
            }
            return .cancel
        }

        /// Its content process ended (memory pressure): start the page again.
        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            webView.load(URLRequest(url: HtmlPreviewWebView.url))
        }
    }
}

/// Serves one preview's document, with the preview's CSP.
final class PreviewSchemeHandler: NSObject, WKURLSchemeHandler {
    var html = ""

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else {
            task.didFailWithError(URLError(.badURL))
            return
        }
        let found = url.path == HtmlPreviewWebView.url.path
        let response = HTTPURLResponse(
            url: url,
            statusCode: found ? 200 : 404,
            httpVersion: "HTTP/1.1",
            headerFields: [
                "Content-Type": "text/html; charset=utf-8",
                "Content-Security-Policy": HtmlPreviewDocument.contentSecurityPolicy,
                "X-Content-Type-Options": "nosniff",
                "Cache-Control": "no-store",
            ]
        )!
        task.didReceive(response)
        if found { task.didReceive(Data(html.utf8)) }
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}
