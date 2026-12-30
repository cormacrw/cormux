import LocalAuthentication
import UIKit

enum Biometrics {
    /// Asks for Face ID (or the passcode) before an approval, when the setting is on. A phone
    /// with neither set up can't be asked, so the approval goes ahead.
    static func confirm(_ reason: String) async -> Bool {
        guard Prefs.flag(Prefs.faceIDToApprove, default: true) else { return true }
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else { return true }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }

    static var available: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
    }
}

enum Haptics {
    static func approved() {
        UINotificationFeedbackGenerator().notificationOccurred(.success)
    }

    static func denied() {
        UINotificationFeedbackGenerator().notificationOccurred(.warning)
    }

    static func failed() {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
    }
}
