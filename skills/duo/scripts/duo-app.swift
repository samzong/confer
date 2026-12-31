import AppKit
import Foundation
import WebKit

private func runBoardScript(at scriptPath: String) -> Result<URL, Error> {
  let process = Process()
  let outPipe = Pipe()
  let errPipe = Pipe()
  var env = ProcessInfo.processInfo.environment
  let basePath = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
  env["PATH"] = env["PATH"].map { "\($0):\(basePath)" } ?? basePath
  process.environment = env
  process.executableURL = URL(fileURLWithPath: "/bin/bash")
  process.arguments = [scriptPath]
  process.standardOutput = outPipe
  process.standardError = errPipe

  do {
    try process.run()
    let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    let stdout = String(data: outData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let stderr = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    guard process.terminationStatus == 0, let url = URL(string: stdout), url.scheme == "http" else {
      let detail = stderr.isEmpty ? (stdout.isEmpty ? "Exit status \(process.terminationStatus)" : stdout) : stderr
      return .failure(NSError(domain: "DuoApp", code: Int(process.terminationStatus), userInfo: [NSLocalizedDescriptionKey: detail]))
    }
    return .success(url)
  } catch {
    return .failure(error)
  }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKUIDelegate {
  private var window: NSWindow!
  private var webView: WKWebView!
  private var titleObserver: NSKeyValueObservation?
  private var urlObserver: NSKeyValueObservation?
  private var usageTimer: Timer?
  private var currentSlug: String?
  private var isRefreshingUsage = false
  private var boardHost: String = "127.0.0.1"
  private var boardPort: Int?

  func applicationDidFinishLaunching(_ notification: Notification) {
    setupMenus()
    setupWindow()
    startBoard()
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    true
  }

  private func resolveBoardScript() -> String {
    if let envPath = ProcessInfo.processInfo.environment["DUO_BOARD_SCRIPT"], !envPath.isEmpty {
      return envPath
    }
    if let plistPath = Bundle.main.object(forInfoDictionaryKey: "DuoBoardScript") as? String,
       FileManager.default.isExecutableFile(atPath: plistPath) {
      return plistPath
    }
    return ""
  }

  private func resolveUsageScript() -> String {
    if let envPath = ProcessInfo.processInfo.environment["DUO_USAGE_SCRIPT"], !envPath.isEmpty {
      return envPath
    }
    if let plistPath = Bundle.main.object(forInfoDictionaryKey: "DuoUsageScript") as? String,
       FileManager.default.isExecutableFile(atPath: plistPath) {
      return plistPath
    }
    return URL(fileURLWithPath: resolveBoardScript())
      .deletingLastPathComponent()
      .appendingPathComponent("duo-usage.py").path
  }

  private func extractSlug(from url: URL?) -> String? {
    guard let url,
          let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
          let slug = components.queryItems?.first(where: { $0.name == "slug" })?.value,
          slug.range(of: "^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$", options: .regularExpression) != nil else {
      return nil
    }
    return slug
  }

  private func triggerUsageRefresh() {
    guard let slug = currentSlug, window.isVisible, !window.isMiniaturized, !isRefreshingUsage else {
      return
    }
    let scriptPath = resolveUsageScript()
    guard FileManager.default.isReadableFile(atPath: scriptPath) else { return }
    isRefreshingUsage = true
    Task.detached(priority: .utility) {
      let process = Process()
      var env = ProcessInfo.processInfo.environment
      let homeBin = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".cargo/bin").path
      let basePath = "\(homeBin):/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
      env["PATH"] = env["PATH"].map { "\($0):\(basePath)" } ?? basePath
      process.environment = env
      process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
      process.arguments = ["python3", scriptPath, "--", slug]
      process.standardOutput = FileHandle.nullDevice
      process.standardError = FileHandle.nullDevice
      try? process.run()
      process.waitUntilExit()
      await MainActor.run {
        self.isRefreshingUsage = false
      }
    }
  }

  private func setupWindow() {
    let config = WKWebViewConfiguration()
    webView = WKWebView(frame: .zero, configuration: config)
    webView.navigationDelegate = self
    webView.uiDelegate = self
    webView.allowsBackForwardNavigationGestures = true

    window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1320, height: 860),
      styleMask: [.titled, .closable, .miniaturizable, .resizable],
      backing: .buffered,
      defer: false
    )
    window.title = "Duo"
    window.titleVisibility = .hidden
    window.titlebarAppearsTransparent = true
    window.minSize = NSSize(width: 420, height: 520)
    window.backgroundColor = NSColor(name: nil) { appearance in
      let match = appearance.bestMatch(from: [.darkAqua, .aqua])
      if match == .darkAqua {
        return NSColor(red: 0.071, green: 0.098, blue: 0.137, alpha: 1)
      }
      return NSColor(red: 0.949, green: 0.957, blue: 0.973, alpha: 1)
    }
    window.contentView = webView
    window.center()
    window.setFrameAutosaveName("DuoBoardWindow")
    window.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)

    titleObserver = webView.observe(\.title, options: [.new]) { [weak self] view, _ in
      Task { @MainActor in
        let raw = view.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let cleaned = raw
          .replacingOccurrences(of: " · Wave-DAG", with: "")
          .replacingOccurrences(of: " · Duo", with: "")
        self?.window.title = cleaned.isEmpty || cleaned == "Wave-DAG" || cleaned == "Duo"
          ? "Duo"
          : "\(cleaned) — Duo"
      }
    }

    urlObserver = webView.observe(\.url, options: [.new]) { [weak self] view, _ in
      Task { @MainActor in
        guard let self else { return }
        let nextSlug = self.extractSlug(from: view.url)
        if nextSlug != self.currentSlug {
          self.currentSlug = nextSlug
          self.triggerUsageRefresh()
        }
      }
    }

    usageTimer = Timer.scheduledTimer(withTimeInterval: 45, repeats: true) { [weak self] _ in
      Task { @MainActor in
        self?.triggerUsageRefresh()
      }
    }
  }

  private func startBoard() {
    let scriptPath = resolveBoardScript()
    guard !scriptPath.isEmpty, FileManager.default.isExecutableFile(atPath: scriptPath) else {
      showError("Board script not found. Set DUO_BOARD_SCRIPT, or run install-app.sh from the Duo skill directory.")
      return
    }
    Task.detached(priority: .userInitiated) {
      let result = runBoardScript(at: scriptPath)
      await MainActor.run {
        switch result {
        case .success(let url):
          self.boardHost = url.host ?? "127.0.0.1"
          self.boardPort = url.port
          self.webView.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData))
        case .failure(let error):
          self.showError(error.localizedDescription)
        }
      }
    }
  }

  private func showError(_ message: String) {
    let escaped = message
      .replacingOccurrences(of: "&", with: "&amp;")
      .replacingOccurrences(of: "<", with: "&lt;")
      .replacingOccurrences(of: ">", with: "&gt;")
    let html = """
    <!doctype html><html><head><meta charset="utf-8"><style>
    :root{color-scheme:light dark;--bg:#fafbfd;--card:#fff;--fg:#0b0f17;--muted:#434a59;--line:#dfe3ec;--accent:#0033ff}
    @media(prefers-color-scheme:dark){:root{--bg:#0b1017;--card:#182230;--fg:#f1f5f9;--muted:#cbd5e1;--line:#263345;--accent:#335cff}}
    body{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--fg);font-family:-apple-system,system-ui,sans-serif}
    .card{max-width:460px;padding:24px;border:1px solid var(--line);border-radius:12px;background:var(--card)}
    h1{margin:0 0 8px;font-size:16px}p{margin:0 0 16px;font-size:13px;color:var(--muted);line-height:1.5;word-break:break-word}
    a{display:inline-block;padding:7px 14px;border-radius:999px;background:var(--accent);color:#fff;font-size:13px;font-weight:600;text-decoration:none}
    </style></head><body><div class="card"><h1>Cannot start Duo</h1><p>\(escaped)</p><a href="duo-app://retry">Retry</a></div></body></html>
    """
    webView.loadHTMLString(html, baseURL: nil)
  }

  private func isLocalBoardURL(_ url: URL) -> Bool {
    guard url.scheme == "http" || url.scheme == "https" else { return false }
    let host = url.host ?? ""
    guard host == boardHost || host == "127.0.0.1" || host == "localhost" else { return false }
    if let port = boardPort, let urlPort = url.port, port != urlPort { return false }
    return true
  }

  func webView(
    _ webView: WKWebView,
    decidePolicyFor navigationAction: WKNavigationAction,
    decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
  ) {
    guard let url = navigationAction.request.url else {
      decisionHandler(.allow)
      return
    }
    if url.scheme == "duo-app" && url.host == "retry" {
      decisionHandler(.cancel)
      startBoard()
      return
    }
    if url.scheme == "about" || isLocalBoardURL(url) {
      decisionHandler(.allow)
      return
    }
    NSWorkspace.shared.open(url)
    decisionHandler(.cancel)
  }

  func webView(
    _ webView: WKWebView,
    createWebViewWith configuration: WKWebViewConfiguration,
    for navigationAction: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    if let url = navigationAction.request.url {
      NSWorkspace.shared.open(url)
    }
    return nil
  }

  private func setupMenus() {
    let mainMenu = NSMenu()
    let appItem = NSMenuItem()
    let appMenu = NSMenu()
    appMenu.addItem(withTitle: "Quit Duo", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
    appItem.submenu = appMenu
    mainMenu.addItem(appItem)

    let editItem = NSMenuItem()
    let editMenu = NSMenu(title: "Edit")
    editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
    editMenu.addItem(.separator())
    editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
    editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    editItem.submenu = editMenu
    mainMenu.addItem(editItem)

    let viewItem = NSMenuItem()
    let viewMenu = NSMenu(title: "View")
    viewMenu.addItem(withTitle: "Reload", action: #selector(reloadBoard), keyEquivalent: "r")
    viewMenu.addItem(withTitle: "Back", action: #selector(goBack), keyEquivalent: "[")
    viewMenu.addItem(withTitle: "Forward", action: #selector(goForward), keyEquivalent: "]")
    viewMenu.addItem(.separator())
    viewMenu.addItem(withTitle: "Actual Size", action: #selector(resetZoom), keyEquivalent: "0")
    viewMenu.addItem(withTitle: "Zoom In", action: #selector(zoomIn), keyEquivalent: "=")
    viewMenu.addItem(withTitle: "Zoom Out", action: #selector(zoomOut), keyEquivalent: "-")
    viewItem.submenu = viewMenu
    mainMenu.addItem(viewItem)

    let winItem = NSMenuItem()
    let winMenu = NSMenu(title: "Window")
    winMenu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
    winMenu.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
    winItem.submenu = winMenu
    mainMenu.addItem(winItem)

    NSApp.mainMenu = mainMenu
  }

  @objc private func reloadBoard() { webView.reload() }
  @objc private func goBack() { if webView.canGoBack { webView.goBack() } }
  @objc private func goForward() { if webView.canGoForward { webView.goForward() } }
  @objc private func resetZoom() { webView.pageZoom = 1.0 }
  @objc private func zoomIn() { webView.pageZoom = min(2.0, webView.pageZoom + 0.1) }
  @objc private func zoomOut() { webView.pageZoom = max(0.6, webView.pageZoom - 0.1) }
}

MainActor.assumeIsolated {
  let app = NSApplication.shared
  app.setActivationPolicy(.regular)
  let delegate = AppDelegate()
  app.delegate = delegate
  withExtendedLifetime(delegate) {
    app.run()
  }
}
