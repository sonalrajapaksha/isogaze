// OS-injected click -> first changed window pixels seen through the macOS window server.
// Usage: event_to_pixels <pid> <trials> ; needs Accessibility and Screen Recording permission.
// Measures a real HID-level mouse click, winit/egui handling, wgpu render and compositing, observed by
// polling CGWindowListCreateImage. Resolution is bounded by the capture call (reported as capture_us).
import AppKit
import CoreGraphics

let pid = Int32(CommandLine.arguments[1])!
let trials = Int(CommandLine.arguments[2])!
var tb = mach_timebase_info_data_t(); mach_timebase_info(&tb)
func nowUs() -> Double { Double(mach_absolute_time()) * Double(tb.numer) / Double(tb.denom) / 1000.0 }

func findWindow() -> (CGWindowID, CGRect)? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for w in list where (w[kCGWindowOwnerPID as String] as? Int32) == pid && (w[kCGWindowLayer as String] as? Int) == 0 {
        let b = CGRect(dictionaryRepresentation: w[kCGWindowBounds as String] as! CFDictionary)!
        if b.width > 100 { return (w[kCGWindowNumber as String] as! CGWindowID, b) }
    }
    return nil
}
guard let (wid, bounds) = findWindow() else { print("no window"); exit(2) }
NSRunningApplication(processIdentifier: pid)?.activate(options: [.activateIgnoringOtherApps])
Thread.sleep(forTimeInterval: 1.0)

typealias CaptureFn = @convention(c) (CGRect, UInt32, CGWindowID, UInt32) -> Unmanaged<CGImage>?
let captureFn = unsafeBitCast(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"), to: CaptureFn.self)
func capture() -> UInt64 {
    // Tree/list region of the window: left 520 x top 460 points, below the title bar.
    let region = CGRect(x: bounds.minX, y: bounds.minY + 28, width: 520, height: 460)
    guard let img = captureFn(region, CGWindowListOption.optionIncludingWindow.rawValue, wid, CGWindowImageOption.nominalResolution.rawValue)?.takeRetainedValue(),
          let data = img.dataProvider?.data else { return 0 }
    let n = CFDataGetLength(data); let p = CFDataGetBytePtr(data)!
    var h: UInt64 = 1469598103934665603
    var i = 0
    while i < n { h = (h ^ UInt64(p[i])) &* 1099511628211; i += 4 }
    return h
}
func click(at p: CGPoint) {
    for type in [CGEventType.mouseMoved] { CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap) }
    Thread.sleep(forTimeInterval: 0.15)
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
    Thread.sleep(forTimeInterval: 0.03)
}
// Calibration: time of the capture call alone on a static window.
var cal: [Double] = []
for _ in 0..<50 { let t = nowUs(); _ = capture(); cal.append(nowUs() - t) }
cal.sort()
print("capture_us_median,\(Int(cal[25])),min,\(Int(cal[0])),max,\(Int(cal[49]))")
print("trial,action,event_to_changed_pixels_us")
let target = CGPoint(x: bounds.minX + 88, y: bounds.minY + 145)
for trial in 0..<trials {
    Thread.sleep(forTimeInterval: 0.5)
    let before = capture()
    click(at: target)
    let t0 = nowUs()  // post time of the button release
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: target, mouseButton: .left)!.post(tap: .cghidEventTap)
    var changed = false
    while nowUs() - t0 < 2_000_000 { if capture() != before { changed = true; break } }
    let dt = nowUs() - t0
    print("\(trial),\(trial % 2 == 0 ? "expand" : "collapse"),\(changed ? String(Int(dt)) : "TIMEOUT")")
    fflush(stdout)
}
