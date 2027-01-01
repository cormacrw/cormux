import SwiftUI

/// Lies over the app as it opens, drawn exactly like the launch screen (`UILaunchScreen` in
/// `Cormux-Info.plist`: the yellow with the head at its own size, centred on the whole
/// screen), so the hand-off is seamless, then gives the head a little bounce and fades away.
/// `scripts/cut-ios-launch-face.swift` makes both assets from the app icon.
struct SplashView: View {
    @Binding var visible: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var faceScale: CGFloat = 1
    @State private var fading = false

    var body: some View {
        ZStack {
            Color("LaunchBackground")
            Image("LaunchFace")
                .scaleEffect(faceScale)
        }
        .ignoresSafeArea()
        .opacity(fading ? 0 : 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .task {
            try? await Task.sleep(for: .milliseconds(250))
            if !reduceMotion {
                withAnimation(.spring(duration: 0.25, bounce: 0.5)) { faceScale = 0.9 }
                try? await Task.sleep(for: .milliseconds(150))
                withAnimation(.easeIn(duration: 0.3)) { faceScale = 1.6 }
            }
            withAnimation(.easeIn(duration: 0.3)) { fading = true }
            try? await Task.sleep(for: .milliseconds(320))
            visible = false
        }
    }
}
