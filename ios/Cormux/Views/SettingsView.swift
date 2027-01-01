import SwiftUI

/// The Mac's name, how the connection stands, the runner's power status, and the pairing.
struct SettingsView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @AppStorage(Prefs.accent) private var accentName = Accent.standard.rawValue
    @AppStorage(Prefs.faceIDToApprove) private var faceID = true
    @AppStorage(Prefs.showBanners) private var showBanners = true
    @State private var port = ""
    @State private var confirmUnpair = false
    @FocusState private var portFocused: Bool

    var body: some View {
        Form {
            Section {
                LabeledContent("Status") {
                    HStack(spacing: 6) {
                        Circle().fill(statusColor).frame(width: 8, height: 8).accessibilityHidden(true)
                        Text(statusText)
                    }
                }
                if let home = client.home {
                    LabeledContent("Power", value: Self.powerText(home.power))
                    LabeledContent("Kept awake", value: Self.awakeText(home))
                    if home.keepAwake, home.power.batteryPercent != nil {
                        LabeledContent("Stays awake above", value: "\(home.batteryFloor)%")
                    }
                }
                if client.link == .unreachable || client.link == .connecting {
                    Button("Try again") { client.reconnectNow() }
                }
            } header: {
                Text(client.macName)
            } footer: {
                Text(statusFooter)
            }
            .listRowBackground(theme.cell)

            Section {
                if let pairing = client.pairing {
                    LabeledContent("Address", value: pairing.endpoint.host)
                    LabeledContent("Port") {
                        TextField("Port", text: $port)
                            .keyboardType(.numberPad)
                            .multilineTextAlignment(.trailing)
                            .focused($portFocused)
                            .onSubmit(savePort)
                    }
                }
                Button("Unpair this phone", role: .destructive) { confirmUnpair = true }
            } header: {
                Text("Pairing")
            } footer: {
                Text("Change the port here if you change it in Settings › Remote on your Mac. To pair again, scan a new code.")
            }
            .listRowBackground(theme.cell)

            Section("Appearance") {
                Picker("Accent", selection: $accentName) {
                    ForEach(Accent.allCases) { option in
                        Text(option.name).tag(option.rawValue)
                    }
                }
            }
            .listRowBackground(theme.cell)

            Section {
                Toggle("Show banners", isOn: $showBanners)
            } header: {
                Text("Notifications")
            } footer: {
                Text("Banners show what Cormux raises while this app is open. Cormux can’t notify this phone when the app is closed yet.")
            }
            .listRowBackground(theme.cell)

            Section {
                Toggle("Face ID to approve", isOn: $faceID)
            } header: {
                Text("Security")
            } footer: {
                if !Biometrics.available {
                    Text("This phone has no Face ID or passcode set up, so approvals go ahead without asking.")
                }
            }
            .listRowBackground(theme.cell)
        }
        .tint(theme.fill)
        .scrollContentBackground(.hidden)
        .background(theme.grouped.ignoresSafeArea())
        .navigationTitle("Settings")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .bottomBar)
        .toolbar {
            if portFocused {
                ToolbarItem(placement: .keyboard) {
                    HStack {
                        Spacer()
                        Button("Done") {
                            savePort()
                            portFocused = false
                        }
                    }
                }
            }
        }
        .onAppear { port = pairedPort }
        .onChange(of: portFocused) { _, focused in
            if !focused { savePort() }
        }
        .confirmationDialog(
            "Unpair from \(client.macName)?",
            isPresented: $confirmUnpair,
            titleVisibility: .visible
        ) {
            Button("Unpair", role: .destructive) {
                router.path = []
                client.unpair()
            }
        } message: {
            Text("This phone forgets the Mac. To remove it from the Mac’s list too, use Settings › Remote there.")
        }
    }

    /// The port the phone is paired on, as the field shows it.
    private var pairedPort: String { client.pairing.map { String($0.endpoint.port) } ?? "" }

    private func savePort() {
        guard let value = Int(port), PairingLink.isPort(value) else {
            port = pairedPort
            return
        }
        client.setPort(value)
    }

    private var statusText: String {
        switch client.link {
        case .connected: return "Connected"
        case .connecting: return "Connecting…"
        case .unreachable: return "Can’t reach the Mac"
        case .notPaired: return "Not paired any more"
        case .unpaired: return "Not paired"
        }
    }

    private var statusColor: Color {
        switch client.link {
        case .connected: return .green
        case .connecting: return .yellow
        case .unreachable: return .orange
        case .notPaired, .unpaired: return .red
        }
    }

    private var statusFooter: String {
        switch client.link {
        case .connected:
            return "Agents run on the Mac and carry on when this app is closed."
        case .connecting:
            return "Looking for Cormux on your Mac."
        case .unreachable:
            return "The Mac doesn’t answer. It may be asleep or its lid closed, off Tailscale, or Cormux may not be running. This phone needs Tailscale on too."
        case .notPaired:
            return "The Mac answers but no longer accepts this phone. It was removed in Settings › Remote, or you’re reaching a different copy of Cormux. Unpair, then scan a new code."
        case .unpaired:
            return ""
        }
    }

    static func powerText(_ power: PowerStatus) -> String {
        guard let percent = power.batteryPercent else {
            return power.onAc ? "Plugged in" : "Unknown"
        }
        return power.onAc ? "Plugged in, \(percent)%" : "On battery, \(percent)%"
    }

    static func awakeText(_ home: HomeModel) -> String {
        if home.power.keepingAwake { return "Yes" }
        return home.keepAwake ? "No, battery is low" : "No, turned off on the Mac"
    }
}
