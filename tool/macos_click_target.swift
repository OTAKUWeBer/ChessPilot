// A plain AppKit window that prints the mouse events it receives. The macOS CI job
// drives ChessPilot's real move gestures over it to prove presses reach an app.
import AppKit

final class Target: NSView {
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  private func report(_ name: String) {
    print(name)
    fflush(stdout)
  }
  override func mouseDown(with event: NSEvent) { report("down") }
  override func mouseDragged(with event: NSEvent) { report("dragged") }
  override func mouseUp(with event: NSEvent) { report("up") }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let screen = NSScreen.screens[0].frame
// Top-left corner at (100, 100) points, measured from the top-left of the main display.
let size: CGFloat = 400
let window = NSWindow(
  contentRect: NSRect(x: 100, y: screen.height - 100 - size, width: size, height: size),
  styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = Target(frame: NSRect(x: 0, y: 0, width: size, height: size))
window.backgroundColor = .white
window.level = .floating
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
  print("ready")
  fflush(stdout)
}
DispatchQueue.main.asyncAfter(deadline: .now() + 60) { exit(0) }
app.run()
