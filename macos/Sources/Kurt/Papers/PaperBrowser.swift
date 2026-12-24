import AppKit
import KurtKit
import SwiftUI
import WebKit

/// A paper that its site gives to a person in a browser, though not to a
/// program: where it is to be got, and what it is.
struct PaperErrand: Identifiable {
    let id = UUID()
    let url: URL
    let title: String
    /// The paper of the library it is, when that is known.
    let paper: String?
    /// How the site refused: `challenged`, `not_pdf` or `status`.
    let why: String
    /// What the window showed when the paper was asked for.
    let from: Route

    /// What there is to do, for the person who does it.
    func task(folder: String) -> String {
        let site = url.host() ?? "This site"
        let then = "as soon as the paper opens, Kurt puts it into “\(folder)”."
        switch why {
        case "challenged": return "\(site) wants to see a person before it gives out papers. Do what it asks; \(then)"
        case "not_pdf": return "The link leads to a page. Open the PDF there; \(then)"
        default: return "\(site) did not give the PDF to Kurt. You may have to sign in; \(then)"
        }
    }
}

/// The page a paper is got from, in a web view. Whatever the site asks,
/// the person answers; the PDF it sends then is taken from the page.
@MainActor
@Observable
final class PaperBrowser: NSObject {
    @ObservationIgnored let view: WKWebView
    @ObservationIgnored private let start: URL
    @ObservationIgnored private let take: (Data) -> Void
    /// Where what is being received goes.
    private var files: [WKDownload: URL] = [:]

    private(set) var loading = true
    private(set) var address = ""
    private(set) var problem: (what: String, why: String)?
    private(set) var canGoBack = false

    init(_ start: URL, take: @escaping (Data) -> Void) {
        let config = WKWebViewConfiguration()
        // Kept, as a browser keeps it: a site that has seen the person once
        // need not ask again for the next paper.
        config.websiteDataStore = .default()
        view = WKWebView(frame: .zero, configuration: config)
        self.start = start
        self.take = take
        super.init()
        view.navigationDelegate = self
        view.uiDelegate = self
        view.allowsBackForwardNavigationGestures = true
        view.allowsMagnification = true
        load()
    }

    var receiving: Bool { !files.isEmpty }

    func load() {
        problem = nil
        loading = true
        let url = view.url ?? start
        address = url.absoluteString
        view.load(URLRequest(url: url))
    }

    /// Removes what the sites visited for papers have left behind.
    static func forgetSites() {
        WKWebsiteDataStore.default().removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) {}
    }

    private func shown() {
        address = view.url?.absoluteString ?? address
        canGoBack = view.canGoBack
    }

    private func failed(_ error: any Error) {
        loading = false
        let e = error as NSError
        // A page that turned out to be a download, or that gave way to
        // another one.
        if e.domain == "WebKitErrorDomain" && e.code == 102 { return }
        if e.domain == NSURLErrorDomain && e.code == NSURLErrorCancelled { return }
        problem = ("The page did not open", error.localizedDescription)
    }
}

extension PaperBrowser: WKNavigationDelegate, WKUIDelegate {
    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction) async -> WKNavigationActionPolicy {
        if navigationAction.shouldPerformDownload { return .download }
        // Mail and other applications have nothing to do with it.
        let scheme = navigationAction.request.url?.scheme?.lowercased() ?? ""
        return ["http", "https", "about", "blob", "data"].contains(scheme) ? .allow : .cancel
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        let pdf = navigationResponse.response.mimeType == "application/pdf"
        return pdf || !navigationResponse.canShowMIMEType ? .download : .allow
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        loading = true
        problem = nil
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) { shown() }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        loading = false
        shown()
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) { failed(error) }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) { failed(error) }

    /// What a page opens in a window of its own is shown in this one.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        webView.load(navigationAction.request)
        return nil
    }
}

extension PaperBrowser: WKDownloadDelegate {
    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String) async -> URL? {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("kurt-\(UUID().uuidString)", isDirectory: true)
        guard (try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)) != nil else { return nil }
        let to = dir.appendingPathComponent("paper.pdf")
        files[download] = to
        return to
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let data = received(download) else { return }
        guard data.prefix(1024).range(of: Data("%PDF-".utf8)) != nil else {
            problem = ("No paper came", "What the site sent is not a PDF.")
            return
        }
        take(data)
    }

    func download(_ download: WKDownload, didFailWithError error: any Error, resumeData: Data?) {
        _ = received(download)
        problem = ("The paper did not come through", error.localizedDescription)
    }

    /// What a download has brought, which is over now.
    private func received(_ download: WKDownload) -> Data? {
        guard let file = files.removeValue(forKey: download) else { return nil }
        defer { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
        return try? Data(contentsOf: file)
    }
}

/// The window for a paper that has to be got in a browser.
struct PaperErrandSheet: View {
    let errand: PaperErrand
    @Environment(Workspace.self) private var workspace
    @State private var browser: PaperBrowser?

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(errand.title).font(.headline).lineLimit(1).truncationMode(.tail)
                    Spacer(minLength: 12)
                    Button("Open in Your Browser") { workspace.leave(errand) }
                        .help("There, save the PDF and drop it into Kurt")
                    Button("Cancel", role: .cancel) { workspace.errand = nil }
                        .keyboardShortcut(.cancelAction)
                }
                Text(errand.task(folder: workspace.name))
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(14)
            Divider()
            page
            Divider()
            footer
        }
        .frame(width: 940, height: 680)
        .onAppear {
            guard browser == nil else { return }
            let workspace = workspace, errand = errand
            browser = PaperBrowser(errand.url) { data in Task { await workspace.received(data, for: errand) } }
        }
    }

    @ViewBuilder
    private var page: some View {
        ZStack {
            if let browser {
                BrowserPane(view: browser.view)
                if let problem = browser.problem {
                    ContentUnavailableView {
                        Label(problem.what, systemImage: "wifi.exclamationmark")
                    } description: {
                        Text(problem.why)
                    } actions: {
                        Button("Try Again") { browser.load() }
                    }
                    .background(Color.paper)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var footer: some View {
        HStack(spacing: 8) {
            Button { browser?.view.goBack() } label: { Image(systemName: "chevron.left") }
                .buttonStyle(.borderless)
                .disabled(browser?.canGoBack != true)
                .help("Back")
            if browser?.receiving == true {
                Text("Receiving the PDF…").foregroundStyle(.secondary)
            } else {
                Text(browser?.address ?? "").foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer()
            if browser?.loading == true || browser?.receiving == true { ProgressView().controlSize(.mini) }
        }
        .font(.caption)
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
    }
}

private struct BrowserPane: NSViewRepresentable {
    let view: WKWebView
    func makeNSView(context: Context) -> WKWebView { view }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}

extension Workspace {
    /// Whether a paper that could not be fetched may be got in a browser;
    /// then the window for it opens.
    func getInBrowser(_ error: any Error, title: String, paper: String?, from: Route) -> Bool {
        guard let e = error as? EngineError, let url = e.body["browser"].string.flatMap({ URL(string: $0) }) else { return false }
        errand = PaperErrand(url: url, title: title, paper: paper, why: e.body["why"].str, from: from)
        return true
    }

    /// The PDF that a site gave to the person in the window.
    func received(_ data: Data, for e: PaperErrand) async {
        guard let engine, errand?.id == e.id else { return }
        errand = nil
        do {
            let r = try await engine.post("/api/fs/received", data: data, query: ["url": e.url.absoluteString, "corpus_id": e.paper])
            await arrived(r, title: e.title, from: e.from)
        } catch {
            fail(error)
        }
    }

    /// The person rather uses a browser of their own.
    func leave(_ e: PaperErrand) {
        errand = nil
        NSWorkspace.shared.open(e.url)
        toast("Save the PDF there, and drop it into this window")
    }
}
