import AppKit
import CoreGraphics

let arguments = CommandLine.arguments
let bundle = URL(fileURLWithPath: arguments[1], isDirectory: true)
let configuration = NSWorkspace.OpenConfiguration()
configuration.activates = false
configuration.createsNewApplicationInstance = true
configuration.arguments = [arguments[2]]
configuration.environment = ProcessInfo.processInfo.environment

func checkWindow(of app: NSRunningApplication) -> Bool {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    return windows.contains { window in
        window[kCGWindowOwnerPID as String] as? Int32 == app.processIdentifier
            && window[kCGWindowLayer as String] as? Int == 0
    }
}

Task { @MainActor in
    do {
        let app = try await NSWorkspace.shared.openApplication(at: bundle, configuration: configuration)
        defer {
            if !app.isTerminated {
                _ = app.forceTerminate()
            }
        }
        for _ in 0..<100 {
            if app.isTerminated {
                break
            }
            if checkWindow(of: app) {
                print("OpenPnP desktop opened an on-screen window (PID \(app.processIdentifier)).")
                _ = app.terminate()
                for _ in 0..<30 {
                    if app.isTerminated {
                        exit(EXIT_SUCCESS)
                    }
                    try await Task.sleep(nanoseconds: 100_000_000)
                }
                throw CocoaError(.executableRuntimeMismatch)
            }
            try await Task.sleep(nanoseconds: 100_000_000)
        }
        throw CocoaError(.executableLoad)
    } catch {
        fputs("Could not verify the installed OpenPnP desktop window: \(error)\n", stderr)
        exit(EXIT_FAILURE)
    }
}
RunLoop.main.run()
