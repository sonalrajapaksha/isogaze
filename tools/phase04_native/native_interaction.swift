// Native interaction probe for the real eframe/wgpu browser window, idle or under external load.
// Usage: native_interaction <pid> <mode> <trials>   mode = viewport | cancel | verify
// Needs Accessibility and Screen Recording. Fixture layout (see tools/phase04_native_under_load.py):
// Block [0] row, then its leaf 0 (large, active read of hundreds of MB) and leaf 1 (small cube).
// State is detected from window pixels (status line and tree), never from app internals.
import AppKit
import CoreGraphics

let pid = Int32(CommandLine.arguments[1])!
let mode = CommandLine.arguments[2]
let trials = Int(CommandLine.arguments[3])!
var tb = mach_timebase_info_data_t(); mach_timebase_info(&tb)
func nowUs() -> Double { Double(mach_absolute_time()) * Double(tb.numer) / Double(tb.denom) / 1000.0 }
func sleep(_ s: Double) { Thread.sleep(forTimeInterval: s) }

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
sleep(1.0)

typealias CaptureFn = @convention(c) (CGRect, UInt32, CGWindowID, UInt32) -> Unmanaged<CGImage>?
let captureFn = unsafeBitCast(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"), to: CaptureFn.self)
func hash(_ r: CGRect) -> UInt64 {
    let region = CGRect(x: bounds.minX + r.minX, y: bounds.minY + r.minY, width: r.width, height: r.height)
    guard let img = captureFn(region, CGWindowListOption.optionIncludingWindow.rawValue, wid, CGWindowImageOption.nominalResolution.rawValue)?.takeRetainedValue(),
          let data = img.dataProvider?.data else { return 0 }
    let n = CFDataGetLength(data); let p = CFDataGetBytePtr(data)!
    var h: UInt64 = 1469598103934665603
    var i = 0
    while i < n { h = (h ^ UInt64(p[i])) &* 1099511628211; i += 4 }
    return h
}
let treeRect = CGRect(x: 0, y: 28, width: 520, height: 460)
let statusRect = CGRect(x: 0, y: 112, width: 520, height: 24)
func tree() -> UInt64 { hash(treeRect) }
let priorRect = CGRect(x: 8, y: 339, width: 300, height: 14)  // "Last completed block: N points, M cells"
func prior() -> UInt64 { hash(priorRect) }
func status() -> UInt64 { hash(statusRect) }

func pt(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: bounds.minX + x, y: bounds.minY + y) }
let blockRow = pt(88, 145), leaf0 = pt(60, 169), leaf1 = pt(60, 193), cancelButton = pt(434, 79)
func post(_ type: CGEventType, _ p: CGPoint) { CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap) }
func click(_ p: CGPoint) { post(.mouseMoved, p); sleep(0.12); post(.leftMouseDown, p); sleep(0.03); post(.leftMouseUp, p) }
/// Press now, return the post time of the release and poll `changed` until true or timeout.
func timedClick(_ p: CGPoint, until changed: () -> Bool, timeoutUs: Double = 5_000_000) -> Double? {
    post(.mouseMoved, p); sleep(0.12); post(.leftMouseDown, p); sleep(0.03)
    let t0 = nowUs(); post(.leftMouseUp, p)
    while nowUs() - t0 < timeoutUs { if changed() { return nowUs() - t0 } }
    return nil
}
func settle(_ f: () -> UInt64, quiet: Double = 0.6, limit: Double = 20) -> UInt64 {
    var last = f(); var since = nowUs(); let start = nowUs()
    while nowUs() - start < limit * 1e6 {
        let h = f()
        if h != last { last = h; since = nowUs() } else if nowUs() - since > quiet * 1e6 { break }
    }
    return last
}
func lsofOpen(_ needle: String) -> Bool {
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/sbin/lsof"); p.arguments = ["-p", String(pid)]
    let out = Pipe(); p.standardOutput = out; try! p.run(); p.waitUntilExit()
    return String(data: out.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)!.contains(needle)
}

func shot(_ name: String) {
    guard let dir = ProcessInfo.processInfo.environment["NI_SHOTS"] else { return }
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-l", String(wid), dir + "/" + name + ".png"]; try! p.run(); p.waitUntilExit()
}
// Setup: expand Block [0], publish the small cube (prior output), learn the idle/done states.
click(blockRow); sleep(0.5); shot("1-expanded")
let hIdle = settle(status)
click(leaf1); sleep(1.5); shot("2a-after-leaf-click"); let hCube = settle(status); shot("2-cube"); let hPrior = prior()
// Learn the reading state: start the large read and sample the status while it runs.
click(leaf0)
var hReading: UInt64 = 0
let learnStart = nowUs()
while nowUs() - learnStart < 3e6 { let h = status(); if h != hCube { hReading = h; break } }
shot("3-reading")
let doneStart = nowUs()
while status() == hReading && nowUs() - doneStart < 180e6 {}
let hBigDone = settle(status, quiet: 1.0, limit: 60)
print("learned,idle=\(hIdle != hCube),reading=\(hReading != 0 && hReading != hBigDone),states=\(Set([hIdle, hCube, hReading, hBigDone]).count)")
if hReading == 0 || hReading == hBigDone { print("could not observe an active read state"); exit(3) }
click(leaf1); _ = settle(status)

func startBigRead() -> Bool {
    click(leaf0)
    let t = nowUs()
    while nowUs() - t < 3e6 { if status() == hReading { return true } }
    return false
}
var hCancelled: UInt64 = 0
func learnCancelled() {
    if !startBigRead() { print("read did not start"); exit(4) }
    click(cancelButton)
    hCancelled = settle(status, quiet: 1.0)
    shot("4-cancelled")
    click(leaf1); _ = settle(status)
}
func waitIdle() {
    let t = nowUs()
    while status() == hReading && nowUs() - t < 180e6 {}
    _ = settle(status, quiet: 1.0, limit: 60)
}

switch mode {
case "viewport":
    print("trial,action,active_read_at_click,event_to_changed_pixels_us,active_read_at_response")
    for trial in 0..<trials {
        if !startBigRead() { print("\(trial),read_not_started"); continue }
        for action in ["collapse", "expand"] {
            let activeBefore = status() == hReading
            let before = tree()
            let dt = timedClick(blockRow) { tree() != before }
            let activeAfter = status() == hReading
            print("\(trial),\(action),\(activeBefore),\(dt.map { String(Int($0)) } ?? "TIMEOUT"),\(activeAfter)")
            fflush(stdout)
        }
        waitIdle(); click(leaf1); _ = settle(status)
    }
case "cancel":
    learnCancelled()
    print("trial,active_read_at_click,ack_us,stop_us,cancelled_state,prior_result_unchanged,big_file_closed")
    for trial in 0..<trials {
        if !startBigRead() { print("\(trial),read_not_started"); continue }
        let t0 = nowUs() + 150_000  // approximate: timedClick sleeps 0.15 s before the release
        _ = t0
        post(.mouseMoved, cancelButton); sleep(0.12); post(.leftMouseDown, cancelButton); sleep(0.03)
        let active = status() == hReading
        let start = nowUs(); post(.leftMouseUp, cancelButton)
        var ack: Double? = nil, stop: Double? = nil
        while nowUs() - start < 10e6 {
            let h = status()
            if ack == nil && h != hReading { ack = nowUs() - start }
            if h == hCancelled { stop = nowUs() - start; break }
        }
        let final = settle(status, quiet: 0.5)
        shot("5-after-cancel-\(trial)")
        let cancelled = (final == hCancelled)
        print("\(trial),\(active),\(ack.map { String(Int($0)) } ?? "NONE"),\(stop.map { String(Int($0)) } ?? "NONE"),\(cancelled),\(prior() == hPrior),\(!lsofOpen("big.vtu"))")
        fflush(stdout)
        click(leaf1); _ = settle(status)
    }
case "verify":
    print("trial,big_file_open_while_reading,big_file_open_after_cancel")
    learnCancelled()
    for trial in 0..<trials {
        if !startBigRead() { print("\(trial),read_not_started"); continue }
        let openDuring = lsofOpen("big.vtu")
        click(cancelButton); _ = settle(status, quiet: 0.8)
        print("\(trial),\(openDuring),\(lsofOpen("big.vtu"))"); fflush(stdout)
        click(leaf1); _ = settle(status)
    }
default: print("unknown mode")
}
