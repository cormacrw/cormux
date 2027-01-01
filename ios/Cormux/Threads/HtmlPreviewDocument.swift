import Foundation

/// `html-preview.ts`: the document an `html-preview` block's web view loads. A fragment gets a
/// transparent page around it in the reply's type; a whole document is the author's, and is
/// shown as a browser would, on white.
enum HtmlPreviewDocument {
    /// The reply's text style, so a fragment reads as part of the reply.
    struct Style: Equatable {
        var dark: Bool
        var fontSize: Int
        /// A CSS colour for the text.
        var color: String
    }

    /// How far a fragment's page reaches past the text column, so shadows and rings aren't cut.
    static let bleed = 8

    /// The preview's source, as sent: `Content-Security-Policy` for every document. Scripts run,
    /// with an opaque origin, and load nothing but https. The same policy as the Mac's
    /// `html_preview.rs`.
    static let contentSecurityPolicy =
        "default-src https: data: blob: 'unsafe-inline' 'unsafe-eval'; form-action 'none'; sandbox allow-scripts"

    private static let whole = try! NSRegularExpression(pattern: #"<!doctype|<html[\s>]"#, options: [.caseInsensitive])

    static func isWholeDocument(_ code: String) -> Bool {
        whole.firstMatch(in: code, range: NSRange(location: 0, length: (code as NSString).length)) != nil
    }

    /// The page for `code`, and whether it is a fragment.
    static func page(_ code: String, style: Style) -> (html: String, fragment: Bool) {
        if isWholeDocument(code) { return (code, false) }
        let color = style.color.filter { !"<>\"".contains($0) }
        let css = "html{background:transparent}body{margin:\(bleed)px;font-family:-apple-system,system-ui,sans-serif;"
            + "font-size:\(style.fontSize)px;line-height:1.5;color:\(color);-webkit-text-size-adjust:100%}"
        let head = "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
            + "<meta name=\"color-scheme\" content=\"\(style.dark ? "dark" : "light")\"><style>\(css)</style>"
        return ("<!doctype html><html><head>\(head)</head><body>\(code)</body></html>", true)
    }
}
