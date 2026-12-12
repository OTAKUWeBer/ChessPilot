import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  private var desktopChannel: FlutterMethodChannel?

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
      case "returnTarget":
        // Returning the pointer to the Play button is not implemented on macOS yet.
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
    desktopChannel = channel

    super.awakeFromNib()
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
