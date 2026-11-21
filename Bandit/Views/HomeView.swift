import DongleProtocol
import SwiftUI

/// The dongle at a glance: the profile gestures go to (swipe the card for the next), the other
/// profiles to switch to, the devices, and a cheat sheet for the band.
struct HomeView: View {
    @Environment(DongleModel.self) private var model
    @State private var renaming: DongleStatus.Host?
    @State private var newName = ""
    @State private var forgetting: DongleStatus.Host?

    private var link: DongleLink { model.link }
    private var status: DongleStatus? { link.status }

    var body: some View {
        Group {
            if let status, link.isReady {
                List {
                    Section {
                        HeroCard(status: status)
                            .listRowInsets(EdgeInsets())
                        if let host = status.activeHost {
                            ProfileCarousel(host: host, current: host.profile ?? status.mode)
                                .listRowInsets(EdgeInsets(top: 12, leading: 0, bottom: 4, trailing: 0))
                        }
                    }
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    if model.updater.updateAvailable, let release = model.updater.release { updateRow(release) }
                    devices(status)
                    if status.supportsProfiles, let host = status.activeHost {
                        OnTheBandSection(host: host, profileID: host.profile ?? status.mode)
                    }
                }
                .listSectionSpacing(20)
            } else {
                ConnectingView()
            }
        }
        .screenBackground()
        .navigationTitle("Bandit")
        .refreshable { link.readStatus() }
        .alert("Rename device", isPresented: renamingShown, presenting: renaming) { host in
            TextField("Name", text: $newName)
            Button("Rename") { link.send(.name(host.handle, newName)) }
                .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
            Button("Cancel", role: .cancel) {}
        } message: { host in
            Text("The dongle shows this name for host \(host.handle).")
        }
        .confirmationDialog("Forget \(forgetting?.displayName ?? "this device")?", isPresented: forgettingShown,
                            titleVisibility: .visible, presenting: forgetting) { host in
            Button("Forget", role: .destructive) { link.send(.forget(host.handle)) }
        } message: { host in
            Text(host.handle == status?.you
                 ? "This deletes the dongle's pairing with this iPhone: the remote and this app stop working until you pair it again in Settings › Bluetooth, while a pairing window is open."
                 : "This deletes its pairing. To use it again, open a pairing window and pair it again from its Bluetooth settings.")
        }
    }

    private var renamingShown: Binding<Bool> { Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }) }
    private var forgettingShown: Binding<Bool> { Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }) }

    private func updateRow(_ release: DongleRelease) -> some View {
        Section {
            Button { model.sheet = .firmware } label: {
                HStack(spacing: 12) {
                    SymbolTile(symbol: "arrow.down", tint: Theme.mint, size: 30)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Firmware \(release.version) is ready").foregroundStyle(.primary)
                        Text("Install it over Bluetooth in a minute or two").font(.footnote).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                }
            }
        }
    }

    // MARK: devices

    private func devices(_ status: DongleStatus) -> some View {
        Section {
            ForEach(status.hosts) { host in
                HStack(spacing: 0) {
                    Button { link.send(.target(host.handle)) } label: {
                        HostRow(host: host, isYou: host.handle == status.you,
                                profileName: model.profileName(id: host.profile ?? (host.active ? status.mode : nil)),
                                showsProfile: host.profile != nil || host.active)
                    }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.primary)
                    .sensoryFeedback(.selection, trigger: host.active)
                    Menu { hostMenu(host, status: status) } label: {
                        Image(systemName: "ellipsis.circle").font(.title3).frame(width: 40, height: 36).contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                }
                .contextMenu { hostMenu(host, status: status) }
                .swipeActions {
                    Button(role: .destructive) { forgetting = host } label: { Label("Forget", systemImage: "trash") }
                    Button { newName = host.name; renaming = host } label: { Label("Rename", systemImage: "pencil") }
                }
            }
            Button { model.sheet = .pairing } label: { Label("Add a device", systemImage: "plus") }
                .disabled(status.hosts.count >= 5)
        } header: {
            Text("Devices")
        } footer: {
            Text(status.hosts.count >= 5
                 ? "Five is the most the dongle takes: forget one first."
                 : status.hosts.isEmpty
                 ? "Nothing is paired yet. Add your Mac, phone or TV to send it gestures."
                 : "\(status.hosts.count) of 5 · Tap one to send it gestures.")
        }
    }

    @ViewBuilder
    private func hostMenu(_ host: DongleStatus.Host, status: DongleStatus) -> some View {
        if status.supportsProfiles {
            let profiles = model.switchableProfiles.filter { $0.allows(host.type) }
            Picker(selection: Binding(get: { host.profile ?? "" }, set: { model.switchProfile($0, host: host.handle) })) {
                ForEach(profiles, id: \.uid) { profile in
                    Label(profile.name, systemImage: profile.displaySymbol).tag(profile.id)
                }
            } label: { Label("Profile", systemImage: "rectangle.stack") }
            .pickerStyle(.menu)
        }
        if host.type.hasKeyboard {
            Picker(selection: Binding(get: { host.type }, set: { link.send(.hostType(host.handle, $0)) })) {
                ForEach(DongleCommand.HostType.allCases.filter(\.hasKeyboard), id: \.self) { type in
                    Label(type.label, systemImage: type.symbol).tag(type)
                }
            } label: { Label("Kind of device", systemImage: "desktopcomputer") }
            .pickerStyle(.menu)
        }
        Button { newName = host.name; renaming = host } label: { Label("Rename", systemImage: "pencil") }
        Button(role: .destructive) { forgetting = host } label: { Label("Forget", systemImage: "trash") }
    }
}

/// The active device's profile, big: swipe it sideways for the previous or next profile.
struct HeroCard: View {
    @Environment(DongleModel.self) private var model
    let status: DongleStatus
    @State private var drag: CGFloat = 0
    @State private var swiped = 0

    var body: some View {
        let host = status.activeHost
        let profileID = host?.profile ?? status.mode
        let profile = model.profile(id: profileID)
        let tint = profile?.tint ?? Theme.accent
        let light = Theme.light(tint)
        let profiles = host.map { host in model.switchableProfiles.filter { $0.allows(host.type) } } ?? []
        let index = profiles.firstIndex { $0.id == profileID }
        TintCard(tint: tint) {
            // The text on the left, the band centred on the right (the card's whole height), the
            // profile's dots at the bottom like a page control.
            HStack(alignment: .center, spacing: 8) {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 6) {
                        if let host {
                            Text(index.map { "PROFILE \($0 + 1) OF \(profiles.count)" } ?? "PROFILE")
                                .font(.caption.weight(.semibold)).tracking(0.5).foregroundStyle(light)
                            Text(model.profileName(id: profileID))
                                .font(.largeTitle.weight(.bold))
                                .lineLimit(1).minimumScaleFactor(0.6)
                                .fixedSize(horizontal: false, vertical: true)
                                .contentTransition(.opacity)
                            Label(host.displayName, systemImage: host.type.symbol)
                                .font(.subheadline).foregroundStyle(light)
                        } else {
                            Text("NO DEVICE").font(.caption.weight(.semibold)).tracking(0.5).foregroundStyle(light)
                            Text("Add a device").font(.title.weight(.bold))
                            Text("Pair your Mac, phone or TV, and gestures go to it.").font(.subheadline).foregroundStyle(light)
                        }
                    }
                    .offset(x: drag)
                    .animation(.spring(response: 0.35, dampingFraction: 0.8), value: profileID)
                    if host != nil, let description = profile?.description, !description.isEmpty {
                        Text(description).font(.callout).foregroundStyle(light).lineLimit(2)
                    }
                    HStack(spacing: 6) {
                        // The band's state as its colour alone (green: live); VoiceOver reads it.
                        Circle().fill(BandState.color(status.band?.state)).frame(width: 8, height: 8)
                            .accessibilityLabel(status.band.map { BandState.describe($0.state) } ?? "No band")
                        if let battery = status.band?.battery { BatteryLabel(percent: battery, charging: status.band?.charging == true) }
                    }
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(light)
                    if host == nil {
                        Button { model.sheet = .pairing } label: { Label("Add a device", systemImage: "plus") }
                            .glassButton(prominent: true).tint(tint)
                    }
                }
                .layoutPriority(1)
                Spacer(minLength: 0)
                BandImage(size: 104)
            }
            .padding(20)
            .overlay(alignment: .bottom) {
                if host != nil, status.supportsProfiles, profiles.count > 1 {
                    PageDots(count: profiles.count, current: index, tint: tint).padding(.bottom, 9)
                }
            }
        }
        .foregroundStyle(.white)
        .contentShape(Rectangle())
        .gesture(status.supportsProfiles && host != nil ? swipe : nil)
        .sensoryFeedback(.impact(weight: .medium), trigger: swiped)
        .accessibilityElement(children: .combine)
        .accessibilityHint(status.supportsProfiles && host != nil ? "Swipe sideways for another profile" : "")
        .accessibilityAction(named: "Next profile") { model.link.send(.profileNext) }
        .accessibilityAction(named: "Previous profile") { model.link.send(.profilePrevious) }
    }

    private var swipe: some Gesture {
        DragGesture(minimumDistance: 20)
            .onChanged { value in
                guard abs(value.translation.width) > abs(value.translation.height) else { return }
                drag = value.translation.width / 3
            }
            .onEnded { value in
                withAnimation(.spring(response: 0.35, dampingFraction: 0.7)) { drag = 0 }
                guard abs(value.translation.width) > 70, abs(value.translation.width) > abs(value.translation.height) else { return }
                model.link.send(value.translation.width < 0 ? .profileNext : .profilePrevious)
                swiped += 1
            }
    }
}

/// The band's battery: red when low.
struct BatteryLabel: View {
    let percent: Int
    let charging: Bool

    var body: some View {
        let low = percent <= 15 && !charging
        HStack(spacing: 4) {
            Image(systemName: charging ? "battery.100.bolt" : percent > 60 ? "battery.100" : percent > 25 ? "battery.50" : "battery.25")
            Text("\(percent)%").monospacedDigit()
        }
        .foregroundStyle(low ? AnyShapeStyle(Theme.danger) : AnyShapeStyle(.foreground))
        .padding(.leading, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Band battery \(percent) percent\(charging ? ", charging" : "")")
    }
}

/// Which profile of how many, as the Cardputer's dots.
struct PageDots: View {
    let count: Int
    let current: Int?
    let tint: Color

    var body: some View {
        HStack(spacing: 6) {
            ForEach(0..<min(count, 9), id: \.self) { dot in
                Circle()
                    .fill(dot == current ? tint : Theme.tinted(tint, 0.6))
                    .frame(width: dot == current ? 7 : 5, height: dot == current ? 7 : 5)
            }
        }
        .animation(.snappy, value: current)
        .accessibilityHidden(true)
    }
}

/// The profiles the active device may use, to tap.
struct ProfileCarousel: View {
    @Environment(DongleModel.self) private var model
    let host: DongleStatus.Host
    let current: String

    private var supportsProfiles: Bool { model.status?.supportsProfiles == true }

    var body: some View {
        let profiles = model.switchableProfiles.filter { $0.allows(host.type) }
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    ForEach(profiles, id: \.uid) { profile in
                        let selected = profile.id == current
                        Button { select(profile) } label: {
                            VStack(alignment: .leading, spacing: 10) {
                                SymbolTile(symbol: profile.displaySymbol, tint: profile.tint, size: 30)
                                Text(profile.name).font(.subheadline.weight(.medium)).foregroundStyle(.primary).lineLimit(1)
                            }
                            .frame(width: 92, alignment: .leading)
                            .padding(12)
                            .glass(selected ? profile.tint : nil, in: RoundedRectangle(cornerRadius: 20, style: .continuous), interactive: true)
                        }
                        .buttonStyle(PressableStyle())
                        .id(profile.id)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 2)
            }
            .onAppear { proxy.scrollTo(current, anchor: .center) }
            .onChange(of: current) { _, id in withAnimation { proxy.scrollTo(id, anchor: .center) } }
        }
        .sensoryFeedback(.selection, trigger: current)
    }

    private func select(_ profile: GestureProfile) {
        if supportsProfiles {
            model.switchProfile(profile.id)
        } else if let mode = DongleCommand.Mode(rawValue: profile.id) {
            // Older firmware: the built-in profiles were its modes.
            model.link.send(.mode(mode))
        }
    }
}

/// How to drive it from the band: the letter menu's letters and every gesture in the profile.
struct OnTheBandSection: View {
    @Environment(DongleModel.self) private var model
    let host: DongleStatus.Host
    let profileID: String
    @State private var showsGestures = false

    var body: some View {
        let set = model.dongleSet
        let profile = model.profile(id: profileID)
        Section {
            if let set {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 140), spacing: 8)], spacing: 8) {
                    ForEach(Self.letters(set), id: \.self) { letter in
                        letterTile(letter, action: set.menu[letter] ?? "none", set: set)
                    }
                }
                .padding(.vertical, 4)
                if let profile {
                    DisclosureGroup("Every gesture in \(profile.name)", isExpanded: $showsGestures) {
                        ForEach(Self.gestures(in: profile, of: set, for: host.type), id: \.gesture) { item in
                            LabeledContent {
                                Text(ActionKind.summary(item.action, profileName: model.profileName(id:))).multilineTextAlignment(.trailing)
                            } label: {
                                Label { Text(item.gesture.title) } icon: { Image(systemName: item.gesture.symbol).foregroundStyle(item.gesture.tint) }
                            }
                        }
                    }
                }
            } else {
                Text("The dongle runs a profile set this iPhone doesn't have yet. Get it on the Profiles tab to see its letters here.")
                    .foregroundStyle(.secondary)
            }
        } header: {
            Text("On the band")
        } footer: {
            if let set {
                let openers = Self.gestures(in: profile, of: set, for: host.type).filter { $0.action == "menu" }.map(\.gesture.title)
                Text(openers.isEmpty
                     ? "Nothing in \(model.profileName(id: profileID)) opens the letter menu. Bind a gesture to Letter menu to switch from the band."
                     : "The letter menu: \(openers.joined(separator: " or ").lowercased()), let go without turning. After two buzzes, write a letter on any surface.")
            }
        }
    }

    private func letterTile(_ letter: String, action: String, set: GestureProfileSet) -> some View {
        let target = action.hasPrefix("profile:") ? set.profile(id: String(action.dropFirst("profile:".count))) : nil
        let usable = target?.allows(host.type) ?? true
        let tint = target?.tint ?? Theme.accent
        return HStack(spacing: 10) {
            Text(letter)
                .font(.title3.weight(.semibold).monospaced())
                .foregroundStyle(Theme.light(tint))
                .frame(width: 34, height: 34)
                .background(Theme.tinted(tint, 0.3), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text(target?.name ?? ActionKind.summary(action, profileName: model.profileName(id:))).font(.footnote.weight(.semibold)).lineLimit(2)
                if target != nil, !usable { Text("Not for this \(host.type.label.lowercased())").font(.caption2).foregroundStyle(.secondary) }
            }
            Spacer(minLength: 0)
            if target?.id == profileID { Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.mint) }
        }
        .padding(8)
        .background(Color(.tertiarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .opacity(usable ? 1 : 0.5)
    }

    /// Profile letters in profile order, then the rest alphabetically.
    static func letters(_ set: GestureProfileSet) -> [String] {
        let order = Dictionary(set.profiles.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { a, _ in a })
        func rank(_ letter: String) -> Int {
            guard let action = set.menu[letter], action.hasPrefix("profile:") else { return Int.max }
            return order[String(action.dropFirst("profile:".count))] ?? Int.max - 1
        }
        return set.menu.keys.sorted { (rank($0), $0) < (rank($1), $1) }
    }

    /// What each gesture does in `profile` on `type`, the set's `everywhere` bindings included.
    static func gestures(in profile: GestureProfile?, of set: GestureProfileSet?, for type: DongleCommand.HostType) -> [(gesture: ProfileGesture, action: String)] {
        guard let profile else { return [] }
        let set = set ?? GestureProfileSet(profiles: [profile])
        return ProfileGesture.bound(in: Set(profile.gestures.keys).union(set.everywhere.keys)).compactMap { gesture in
            set.action(gesture, in: profile, for: type).map { (gesture, $0) }
        }
    }
}

struct HostRow: View {
    let host: DongleStatus.Host
    let isYou: Bool
    var profileName: String
    var showsProfile: Bool

    var body: some View {
        HStack(spacing: 12) {
            SymbolTile(symbol: host.type.symbol, tint: host.active ? Theme.accent : Color(.systemGray), size: 30)
            VStack(alignment: .leading, spacing: 1) {
                Text(host.displayName).lineLimit(1)
                Text([isYou ? "This iPhone" : host.type.label, showsProfile ? profileName : nil].compactMap { $0 }.joined(separator: " · "))
                    .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            if host.active { Image(systemName: "checkmark").font(.body.weight(.semibold)).foregroundStyle(Theme.accent) }
        }
        .contentShape(Rectangle())
        .accessibilityAddTraits(host.active ? .isSelected : [])
    }
}

/// The link: its state, the device, and what to do when it fails.
struct ConnectionSection: View {
    @Environment(DongleModel.self) private var model

    private var link: DongleLink { model.link }

    private var stateColor: Color {
        switch link.state {
        case .ready: Theme.mint
        case .failed, .bluetooth: Theme.danger
        case .idle: .gray
        default: Theme.accent
        }
    }

    var body: some View {
        Section {
            HStack(spacing: 10) {
                Circle().fill(stateColor).frame(width: 10, height: 10)
                Text(link.state.title).font(.headline)
                Spacer()
                if [.searching, .connecting, .discovering].contains(link.state) { ProgressView().controlSize(.small) }
                if let status = link.status, link.isReady { Text(status.firmware).font(.caption.monospaced()).foregroundStyle(.secondary) }
            }
            if let name = link.peripheralName { InfoRow(label: "Device", value: name) }
            if case .failed(let message) = link.state {
                Text(message).font(.callout).foregroundStyle(link.needsPairing ? Theme.warn : Theme.danger)
                Button("Try again") { link.reconnect() }
            }
            if link.state == .searching {
                Text("Make sure the dongle is powered and paired with this iPhone (Settings › Bluetooth › “\(DongleGATT.advertisedName)”).")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            if let error = link.commandError { Text(error).font(.footnote).foregroundStyle(Theme.danger) }
        } header: {
            Text("Connection")
        }
    }
}

/// Before the dongle is connected: what the link is doing, and what to try.
struct ConnectingView: View {
    @Environment(DongleModel.self) private var model

    private var link: DongleLink { model.link }
    private var failed: Bool {
        switch link.state {
        case .failed, .bluetooth: true
        default: false
        }
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                BandImage(size: 150).opacity(failed ? 0.6 : 1)
                HStack(spacing: 8) {
                    if !failed { ProgressView() }
                    Text(link.isReady ? "Reading the dongle…" : link.state.title).font(.title2.weight(.semibold))
                }
                if let name = link.peripheralName { Text(name).font(.subheadline).foregroundStyle(.secondary) }
                Group {
                    if case .failed(let message) = link.state {
                        Text(message).foregroundStyle(link.needsPairing ? Theme.warn : Theme.danger)
                    } else if link.state == .searching {
                        Text("Make sure the dongle is powered and paired with this iPhone (Settings › Bluetooth › “\(DongleGATT.advertisedName)”).")
                            .foregroundStyle(.secondary)
                    }
                    if let error = link.commandError { Text(error).font(.footnote).foregroundStyle(Theme.danger) }
                }
                .font(.callout)
                .multilineTextAlignment(.center)
                if failed {
                    Button { link.reconnect() } label: { Label("Try again", systemImage: "arrow.clockwise") }
                        .glassButton(prominent: true)
                        .padding(.top, 4)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 32)
            .padding(.top, 60)
        }
    }
}
