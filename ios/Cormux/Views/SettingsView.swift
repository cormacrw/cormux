import SwiftUI

/// The Mac's name, how the connection stands, the runner's power status, and the pairing.
struct SettingsView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @AppStorage(Prefs.theme) private var themeName = AppTheme.neutral.rawValue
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
                NavigationLink(value: Router.Route.theme) {
                    HStack {
                        Text("Theme")
                        Spacer()
                        Circle().fill(theme.fill).frame(width: 18, height: 18)
                        Text(theme.name).foregroundStyle(.secondary)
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

struct ThemePicker: View {
    @Environment(\.theme) private var theme
    @AppStorage(Prefs.theme) private var themeName = AppTheme.neutral.rawValue

    var body: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 14), GridItem(.flexible())], spacing: 18) {
                ForEach(AppTheme.allCases) { option in
                    Button {
                        themeName = option.rawValue
                    } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            swatch(option)
                                .padding(4)
                                .overlay {
                                    RoundedRectangle(cornerRadius: 24, style: .continuous)
                                        .strokeBorder(option == theme ? theme.tint : .clear, lineWidth: 2.5)
                                }
                            HStack(spacing: 6) {
                                Text(option.name).foregroundStyle(.primary)
                                if option == theme {
                                    Image(systemName: "checkmark").font(.footnote.weight(.bold))
                                }
                            }
                            .font(.subheadline)
                            .padding(.horizontal, 8)
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(option.name)
                    .accessibilityAddTraits(option == theme ? .isSelected : [])
                }
            }
            .padding(16)
        }
        .background(theme.grouped.ignoresSafeArea())
        .navigationTitle("Theme")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .bottomBar)
    }

    private func swatch(_ option: AppTheme) -> some View {
        RoundedRectangle(cornerRadius: 20, style: .continuous)
            .fill(option.grouped)
            .frame(height: 96)
            .overlay(alignment: .top) {
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(option.cell)
                    .padding(.horizontal, 12)
                    .padding(.top, 14)
                    .overlay(alignment: .topLeading) {
                        VStack(alignment: .leading, spacing: 7) {
                            Capsule().fill(Color.primary.opacity(0.8)).frame(width: 70, height: 7)
                            Capsule().fill(option.secondary.opacity(0.7)).frame(width: 46, height: 6)
                        }
                        .padding(.leading, 24)
                        .padding(.top, 28)
                    }
                    .overlay(alignment: .bottomTrailing) {
                        Capsule().fill(option.fill).frame(width: 34, height: 18)
                            .padding(.trailing, 22)
                            .padding(.bottom, 14)
                    }
            }
            .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(Color(uiColor: .separator), lineWidth: 0.5)
            }
            .accessibilityHidden(true)
    }
}
