import AppKit
import KurtKit
import SwiftUI
import WebKit

/// The typeset page beside a LaTeX source: the document rendered with
/// KaTeX on every keystroke. The page itself lives in
/// `Resources/Preview`; this class drives it and hears what is done to it.
@MainActor
final class PreviewController: NSObject, WKScriptMessageHandler, WKNavigationDelegate, WKUIDelegate {
    let webView: WKWebView
    private var ready = false
    private var queued: [String] = []
    var onMessage: ((JSON) -> Void)?

    init(workspace: URL) {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(WorkspaceFiles(root: workspace), forURLScheme: "kurt-file")
        let controller = WKUserContentController()
        config.userContentController = controller
        config.preferences.setValue(true, forKey: "developerExtrasEnabled")
        webView = WKWebView(frame: .zero, configuration: config)
        super.init()
        controller.add(WeakHandler(self), name: "kurt")
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.setValue(false, forKey: "drawsBackground")
        webView.allowsMagnification = true
        resize()
        NotificationCenter.default.addObserver(self, selector: #selector(resize), name: TextSize.changed, object: nil)
        if let dir = PreviewController.resources {
            webView.loadFileURL(dir.appendingPathComponent("index.html"), allowingReadAccessTo: dir)
        } else {
            webView.loadHTMLString("<p style='font:13px -apple-system;color:#888;padding:30px'>The typeset preview is missing from this build (Resources/Preview).</p>", baseURL: nil)
        }
    }

    @objc private func resize() { webView.pageZoom = TextSize.scale }

    /// Where something on the page is in its view. The page is flipped
    /// against that, and counts in points of its own.
    func box(_ m: JSON) -> NSRect {
        let k = Double(webView.pageZoom)
        let r = NSRect(x: (m["x"].double ?? 0) * k, y: (m["y"].double ?? 0) * k, width: (m["w"].double ?? 1) * k, height: (m["h"].double ?? 1) * k)
        return webView.isFlipped ? r : NSRect(x: r.minX, y: webView.bounds.height - r.maxY, width: r.width, height: r.height)
    }

    static var resources: URL? {
        let dir = Bundle.main.resourceURL?.appendingPathComponent("Preview", isDirectory: true)
        if let dir, FileManager.default.fileExists(atPath: dir.appendingPathComponent("index.html").path) { return dir }
        // Running from the package during development.
        let dev = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../preview/dist", isDirectory: true).standardized
        return FileManager.default.fileExists(atPath: dev.appendingPathComponent("index.html").path) ? dev : nil
    }

    private func call(_ function: String, _ args: [JSON]) {
        let js = "window.kurt && window.kurt.\(function)(\(args.map { $0.text() }.joined(separator: ",")))"
        if ready { webView.evaluateJavaScript(js, completionHandler: nil) } else { queued.append(js) }
    }

    func render(text: String, bibliography: JSON, dir: String) {
        // Only the last render matters while the page loads.
        if !ready { queued.removeAll { $0.contains("kurt.render(") } }
        call("render", [.string(text), bibliography, .string(dir)])
    }

    func sync(line: Int, force: Bool = false) { call("sync", [.number(Double(line)), .bool(force)]) }
    /// Goes back to what was read.
    func turn(to line: Int, part: Double) { call("turn", [.number(Double(line)), .number(part)]) }
    func badges(_ list: JSON) { call("badges", [list]) }
    func lexicon(_ lex: JSON) { call("lexicon", [lex]) }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let m = JSON(any: message.body)
        if m["type"].string == "ready" {
            ready = true
            let pending = queued
            queued = []
            for js in pending { webView.evaluateJavaScript(js, completionHandler: nil) }
            return
        }
        onMessage?(m)
    }

    /// Links in the page open in the browser, not in the pane; links to
    /// concepts open their pages here.
    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard navigationAction.navigationType == .linkActivated else { return .allow }
        if let c = Address.concept(navigationAction.request.url) {
            Launcher.shared.openConcept(c)
        } else if let url = Address.web(navigationAction.request.url) {
            NSWorkspace.shared.open(url)
        }
        return .cancel
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = Address.web(navigationAction.request.url) { NSWorkspace.shared.open(url) }
        return nil
    }
}

/// Keeps the page from holding its controller alive.
private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: (any WKScriptMessageHandler)?
    init(_ target: any WKScriptMessageHandler) { self.target = target }
    func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(c, didReceive: message)
    }
}

/// Serves the workspace's files to the page, for `\includegraphics`.
private final class WorkspaceFiles: NSObject, WKURLSchemeHandler {
    let root: URL
    init(root: URL) { self.root = root.standardizedFileURL }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        let rel = url.path.removingPercentEncoding ?? url.path
        let file = root.appendingPathComponent(rel).standardizedFileURL
        var candidates = [file]
        if file.pathExtension.isEmpty {
            candidates += ["png", "jpg", "jpeg", "pdf", "svg"].map { file.appendingPathExtension($0) }
        }
        guard file.path.hasPrefix(root.path + "/"),
              let found = candidates.first(where: { FileManager.default.fileExists(atPath: $0.path) }),
              var data = try? Data(contentsOf: found) else {
            task.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        var mime = "image/\(found.pathExtension.lowercased() == "jpg" ? "jpeg" : found.pathExtension.lowercased())"
        // A PDF figure is shown as a picture of its first page.
        if found.pathExtension.lowercased() == "pdf", let img = NSImage(contentsOf: found), let tiff = img.tiffRepresentation,
           let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) {
            data = png
            mime = "image/png"
        }
        if found.pathExtension.lowercased() == "svg" { mime = "image/svg+xml" }
        task.didReceive(URLResponse(url: url, mimeType: mime, expectedContentLength: data.count, textEncodingName: nil))
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

struct PreviewPane: NSViewRepresentable {
    let controller: PreviewController
    func makeNSView(context: Context) -> WKWebView { controller.webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}

/// A small card about a concept, shown where the pointer rests on a term.
@MainActor
final class ConceptPopover {
    private let popover = NSPopover()
    private var shownId: String?

    init() {
        popover.behavior = .semitransient
        popover.animates = false
    }

    func show(_ id: String, lexicon: JSON, at rect: NSRect, in view: NSView, open: @escaping (String) -> Void) {
        let c = lexicon["concepts"][id]
        guard !c.isNull else { return }
        if popover.isShown && shownId == id { return }
        shownId = id
        let card = ConceptCard(name: c["name"].str, kind: c["kind"].str, summary: c["summary"].str) { [weak self] in
            self?.close()
            open(id)
        }
        popover.contentViewController = NSHostingController(rootView: card)
        popover.show(relativeTo: rect, of: view, preferredEdge: .maxY)
    }

    func close() {
        if popover.isShown { popover.performClose(nil) }
        shownId = nil
    }
}

private struct ConceptCard: View {
    let name: String
    let kind: String
    let summary: String
    let open: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(name).font(.headline)
                Text(kind).font(.caption).foregroundStyle(.secondary)
            }
            Text(summary.count > 240 ? String(summary.prefix(238)) + "…" : summary)
                .font(Fonts.serif(13.5))
                .foregroundStyle(Color.ink2)
                .fixedSize(horizontal: false, vertical: true)
            Button("More about \(name)", action: open)
                .buttonStyle(.link)
                .font(.callout)
        }
        .padding(14)
        .frame(width: 340, alignment: .leading)
    }
}
