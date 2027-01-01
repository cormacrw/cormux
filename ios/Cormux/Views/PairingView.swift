import SwiftUI
import UIKit
import VisionKit

/// The first screen: nothing is paired, so the only thing to do is scan the code on the Mac.
struct PairingView: View {
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @State private var scanning = false
    @State private var typing = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 20) {
                Spacer()
                Image(systemName: "qrcode.viewfinder")
                    .font(.system(size: 64, weight: .light))
                    .foregroundStyle(theme.tint)
                    .accessibilityHidden(true)
                Text("Pair with your Mac")
                    .font(.title2.weight(.semibold))
                Text("In Cormux on your Mac, open Settings › Remote and choose Pair a phone. Then scan the code it shows.")
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                Spacer()
                Button {
                    scanning = true
                } label: {
                    Label("Scan the code", systemImage: "camera")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(.capsule)
                .controlSize(.large)
                Button("Enter the details instead") { typing = true }
                    .padding(.bottom, 8)
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(theme.grouped.ignoresSafeArea())
            .navigationTitle("Cormux")
            .navigationBarTitleDisplayMode(.inline)
            .sheet(isPresented: $scanning) {
                ScannerSheet { link in
                    scanning = false
                    router.pendingPairing = link
                }
            }
            .sheet(isPresented: $typing) {
                ManualPairingSheet { link in
                    typing = false
                    router.pendingPairing = link
                }
            }
        }
    }
}

/// Shows what a pairing link holds and pairs when the user says so. A link can come from the
/// Camera app or anything else that can open a URL, so it is never acted on unasked.
struct PairConfirmSheet: View {
    let link: PairingLink
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @State private var working = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Mac", value: link.macName ?? "Mac")
                    LabeledContent("Address", value: link.endpoint.host)
                    LabeledContent("Port", value: String(link.endpoint.port))
                } footer: {
                    if client.pairing != nil {
                        Text("This replaces the Mac this phone is paired with now.")
                    }
                }
                if let failure {
                    Section {
                        Label(failure, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle("Pair with this Mac?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button("Pair") { pair() }
                    }
                }
            }
        }
        .presentationDetents([.medium])
        .presentationBackground(theme.backgroundTop)
        .interactiveDismissDisabled(working)
    }

    private func pair() {
        working = true
        failure = nil
        Task {
            do {
                try await client.pair(link, deviceName: UIDevice.current.name)
                dismiss()
            } catch RunnerError.unreachable {
                failure = "That Mac can’t be reached. Check that this phone is on Tailscale and that Cormux is open."
            } catch RunnerError.rejected(_, _, let message) {
                failure = message
            } catch {
                failure = error.localizedDescription
            }
            working = false
        }
    }
}

struct ManualPairingSheet: View {
    var onLink: (PairingLink) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var pasted = ""
    @State private var host = ""
    @State private var port = String(Endpoint.defaultPort)
    @State private var code = ""

    private var link: PairingLink? {
        if let pasted = PairingLink(string: pasted) { return pasted }
        var components = URLComponents()
        components.scheme = "cormux"
        components.host = "pair"
        components.queryItems = [
            URLQueryItem(name: "host", value: host.trimmingCharacters(in: .whitespaces)),
            URLQueryItem(name: "port", value: port.trimmingCharacters(in: .whitespaces)),
            URLQueryItem(name: "code", value: code.trimmingCharacters(in: .whitespaces)),
        ]
        return components.url.flatMap(PairingLink.init(url:))
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("cormux://pair?…", text: $pasted)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                } header: {
                    Text("Pairing link")
                } footer: {
                    Text("Or fill in what Settings › Remote shows on your Mac.")
                }
                Section {
                    TextField("Tailscale address", text: $host)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.numbersAndPunctuation)
                    TextField("Port", text: $port)
                        .keyboardType(.numberPad)
                    TextField("Code", text: $code)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            }
            .navigationTitle("Pair by hand")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Next") { if let link { onLink(link) } }
                        .disabled(link == nil)
                }
            }
        }
    }
}

/// The camera, looking for the QR code Cormux shows.
struct ScannerSheet: View {
    var onLink: (PairingLink) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var notOurs = false

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported && DataScannerViewController.isAvailable {
                    QRScanner { text in
                        if let link = PairingLink(string: text) {
                            onLink(link)
                        } else {
                            notOurs = true
                        }
                    }
                    .ignoresSafeArea(edges: .bottom)
                    .overlay(alignment: .bottom) {
                        Text(notOurs ? "That isn’t a Cormux pairing code." : "Point the camera at the code on your Mac.")
                            .font(.subheadline)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(.regularMaterial, in: Capsule())
                            .padding(.bottom, 32)
                    }
                } else {
                    ContentUnavailableView(
                        "The camera isn’t available",
                        systemImage: "camera.fill",
                        description: Text("Allow camera access for Cormux in Settings, or enter the details by hand.")
                    )
                }
            }
            .navigationTitle("Scan the code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
    }
}

private struct QRScanner: UIViewControllerRepresentable {
    var onText: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onText: onText) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        context.coordinator.onText = onText
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        var onText: (String) -> Void
        private var last: String?

        init(onText: @escaping (String) -> Void) { self.onText = onText }

        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let barcode) in addedItems {
                guard let text = barcode.payloadStringValue, text != last else { continue }
                last = text
                onText(text)
            }
        }
    }
}
