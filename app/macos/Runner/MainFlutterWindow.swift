import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  private var desktopChannel: FlutterMethodChannel?
  /// The app that was in front before ChessPilot, normally the browser with the board.
  private weak var boardApp: NSRunningApplication?
  private var activationObserver: NSObjectProtocol?

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    self.contentViewController = flutterViewController
    // Same logical baseline as Windows and Linux: 380x520, at least 360x480.
    self.title = "ChessPilot"
    self.contentMinSize = NSSize(width: 360, height: 480)
    self.setContentSize(NSSize(width: 380, height: 520))
    self.center()
    // Stay above the browser like on Windows and Linux: ChessPilot clicks the board in
    // another app, which would otherwise push this window behind it. Also show it on
    // every desktop and over a full-screen browser.
    self.level = .floating
    self.collectionBehavior.insert([.canJoinAllSpaces, .fullScreenAuxiliary])
    self.hidesOnDeactivate = false

    RegisterGeneratedPlugins(registry: flutterViewController)

    let channel = FlutterMethodChannel(
      name: "chesspilot/desktop",
      binaryMessenger: flutterViewController.engine.binaryMessenger)
    channel.setMethodCallHandler { [weak self] call, result in
      switch call.method {
      case "setupWindow":
        self?.setupWindow(call.arguments, result: result)
      case "focusBoard":
        self?.focusBoard(result: result)
      case "returnTarget":
        // Returning the pointer to the Play button is not implemented on macOS yet.
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
    desktopChannel = channel

    let own = ProcessInfo.processInfo.processIdentifier
    if let front = NSWorkspace.shared.frontmostApplication,
       front.processIdentifier != own,
       front.activationPolicy == .regular {
      boardApp = front
    }
    activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
      forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
    ) { [weak self] note in
      guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
            app.processIdentifier != own,
            app.activationPolicy == .regular else { return }
      self?.boardApp = app
    }

    super.awakeFromNib()
  }

  private func resolveBoardApp() -> NSRunningApplication? {
    if let app = boardApp, !app.isTerminated, !app.isHidden {
      return app
    }
    let own = ProcessInfo.processInfo.processIdentifier
    guard let list = CGWindowListCopyWindowInfo(
      [.optionOnScreenOnly, .excludeDesktopElements],
      kCGNullWindowID
    ) as? [[String: Any]] else {
      return nil
    }
    for info in list {
      guard let layer = info[kCGWindowLayer as String] as? Int, layer == 0,
            let pid = info[kCGWindowOwnerPID as String] as? pid_t, pid != own,
            let alpha = info[kCGWindowAlpha as String] as? Double, alpha > 0,
            let app = NSRunningApplication(processIdentifier: pid),
            app.activationPolicy == .regular,
            !app.isTerminated, !app.isHidden else {
        continue
      }
      return app
    }
    return nil
  }

  private func waitForActivation(
    of app: NSRunningApplication,
    deadline: Date,
    result: @escaping FlutterResult
  ) {
    if app.isActive {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.04) { result(true) }
      return
    }
    if Date() >= deadline {
      result(false)
      return
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.015) { [weak self] in
      self?.waitForActivation(of: app, deadline: deadline, result: result)
    }
  }

  /// Pressing Play or Auto makes ChessPilot the active app. Some Mac browsers treat the
  /// first click on an inactive window as "bring to front" only, so the move would be
  /// lost; hand focus back to the board's app first. ChessPilot stays visible because
  /// its window floats.
  private func focusBoard(result: @escaping FlutterResult) {
    guard let app = resolveBoardApp() else {
      result(false)
      return
    }
    if app.isActive {
      result(true)
      return
    }
    if #available(macOS 14.0, *) {
      // Cooperative activation on macOS 14+ ignores activate() unless the active app yields.
      NSApplication.shared.yieldActivation(to: app)
      app.activate(from: NSRunningApplication.current, options: [])
    } else {
      app.activate(options: [.activateIgnoringOtherApps])
    }
    waitForActivation(of: app, deadline: Date().addingTimeInterval(0.25), result: result)
  }

  /// During engine setup the window shrinks to the setup panel's height.
  private func setupWindow(_ arguments: Any?, result: FlutterResult) {
    guard let args = arguments as? [String: Any],
          let enabled = args["enabled"] as? Bool,
          let height = args["height"] as? Int,
          (160...600).contains(height) else {
      result(FlutterError(code: "setup", message: "Invalid setup dimensions", details: nil))
      return
    }
    let size = NSSize(width: 380, height: enabled ? CGFloat(height) : 520)
    self.contentMinSize = NSSize(width: 360, height: enabled ? CGFloat(height) : 480)
    self.setContentSize(size)
    result(nil)
  }
}
