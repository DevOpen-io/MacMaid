// Wait until the process owns an on-screen window. Prints milliseconds since start.
// Usage: window-ready <pid> <timeout-ms>
import Cocoa

let pid = Int32(CommandLine.arguments[1])!
let timeoutMs = Int(CommandLine.arguments[2])!
let start = DispatchTime.now()
var waited = 0
while waited <= timeoutMs {
    let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    let visible = info.contains { entry in
        guard let owner = entry[kCGWindowOwnerPID as String] as? Int32, owner == pid else { return false }
        guard let bounds = entry[kCGWindowBounds as String] as? [String: CGFloat] else { return false }
        return (bounds["Width"] ?? 0) > 100 && (bounds["Height"] ?? 0) > 100
    }
    if visible {
        let ms = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1_000_000
        print(String(format: "%.1f", ms))
        exit(0)
    }
    usleep(10_000)
    waited += 10
}
fputs("window-ready: timeout after \(timeoutMs) ms\n", stderr)
exit(2)
