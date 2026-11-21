import ActivityKit
import SwiftUI
import UIKit
import WidgetKit

/// Bandit's Live Activities. The app starts and updates them while it runs (an update keeps it
/// running in the background over Bluetooth); this extension only draws them.
@main
struct BanditWidgets: WidgetBundle {
    var body: some Widget {
        UpdateLiveActivity()
        StatusLiveActivity()
    }
}

// MARK: firmware update

struct UpdateLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: DongleUpdateAttributes.self) { context in
            UpdateLockScreen(version: context.attributes.version, state: context.state, stale: context.isStale)
                .activityBackgroundTint(ActivityPalette.background.opacity(0.92))
                .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { context in
            let state = context.state
            let color = ActivityPalette.color(state.phase)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Label {
                        Text("Dongle").font(.caption.weight(.semibold))
                    } icon: {
                        Image(systemName: state.phase.symbol).foregroundStyle(color)
                    }
                    .padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(state.phase.isFinal ? context.attributes.version : "\(state.percent)%")
                        .font(.title3.monospacedDigit().weight(.semibold))
                        .foregroundStyle(color)
                        .padding(.trailing, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("\(state.phase.title) · firmware \(context.attributes.version)").font(.callout.weight(.semibold))
                        if !state.phase.isFinal { ProgressView(value: state.progress).tint(color) }
                        if !state.detail.isEmpty { Text(state.detail).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
                    }
                }
            } compactLeading: {
                Image(systemName: state.phase.symbol).foregroundStyle(color)
            } compactTrailing: {
                if state.phase.isFinal {
                    Image(systemName: state.phase == .done ? "checkmark" : "xmark").foregroundStyle(color)
                } else {
                    Text("\(state.percent)%").monospacedDigit().foregroundStyle(color)
                }
            } minimal: {
                if state.phase.isFinal {
                    Image(systemName: state.phase.symbol).foregroundStyle(color)
                } else {
                    ProgressView(value: state.progress) { Image(systemName: "cpu").font(.caption2) }
                        .progressViewStyle(.circular)
                        .tint(color)
                }
            }
            .keylineTint(color)
        }
    }
}

struct UpdateLockScreen: View {
    let version: String
    let state: DongleUpdateAttributes.ContentState
    let stale: Bool

    var body: some View {
        let color = ActivityPalette.color(state.phase)
        HStack(alignment: .center, spacing: 14) {
            ZStack {
                Circle().stroke(color.opacity(0.25), lineWidth: 5)
                Circle().trim(from: 0, to: state.phase.isFinal ? 1 : state.progress)
                    .stroke(color, style: StrokeStyle(lineWidth: 5, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                Image(systemName: state.phase.symbol).font(.title3).foregroundStyle(color)
            }
            .frame(width: 52, height: 52)
            VStack(alignment: .leading, spacing: 3) {
                Text("Dongle firmware \(version)").font(.headline)
                HStack {
                    Text(state.phase.title)
                    if !state.phase.isFinal { Text("· \(state.percent)%").monospacedDigit() }
                }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(color)
                if stale {
                    Text("Open Bandit to see how it's going.").font(.caption).foregroundStyle(.secondary)
                } else if !state.detail.isEmpty {
                    Text(state.detail).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(16)
        .foregroundStyle(.white)
    }
}

// MARK: dongle status

struct StatusLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: DongleStatusAttributes.self) { context in
            StatusLockScreen(state: context.state, stale: context.isStale)
                .activityBackgroundTint(ActivityPalette.background.opacity(0.92))
                .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { context in
            let state = context.state
            let tint = state.connected ? ActivityPalette.accent : ActivityPalette.danger
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    BandImage(size: 52).padding(.leading, 2)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    VStack(alignment: .trailing, spacing: 6) {
                        BatteryLabel(battery: state.battery, charging: state.charging).font(.callout.weight(.semibold))
                        StatusPill(state: state, stale: context.isStale)
                    }
                    .padding(.trailing, 4)
                    .frame(maxHeight: .infinity)
                }
                DynamicIslandExpandedRegion(.center) {
                    ProfileTitle(state: state).frame(maxWidth: .infinity, alignment: .leading)
                }
            } compactLeading: {
                Image(systemName: state.hostSymbol).foregroundStyle(tint)
            } compactTrailing: {
                Text(state.profileName).lineLimit(1).frame(maxWidth: 64).foregroundStyle(tint)
            } minimal: {
                Image(systemName: state.connected ? state.profileSymbol : "cable.connector.slash").foregroundStyle(tint)
            }
            .keylineTint(tint)
        }
    }
}

struct StatusLockScreen: View {
    let state: DongleStatusAttributes.ContentState
    let stale: Bool

    var body: some View {
        HStack(spacing: 14) {
            BandImage(size: 60)
            ProfileTitle(state: state)
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 8) {
                BatteryLabel(battery: state.battery, charging: state.charging).font(.title3.weight(.semibold))
                StatusPill(state: state, stale: stale)
            }
        }
        .padding(.vertical, 14)
        .padding(.horizontal, 16)
        .foregroundStyle(.white)
    }
}

/// The band: Meta's product render where tools/fetch-band-photo.sh put it (it isn't in git), or
/// tools/render_band.py's.
struct BandImage: View {
    let size: CGFloat

    var body: some View {
        let image = UIImage(named: "BandPhoto").map(Image.init(uiImage:)) ?? Image("Band")
        image.resizable().interpolation(.high).scaledToFit().frame(width: size, height: size)
    }
}

/// The profile in front, and the host it types into.
struct ProfileTitle: View {
    let state: DongleStatusAttributes.ContentState

    var body: some View {
        // The two icons in one column, so the names line up.
        Grid(alignment: .leading, horizontalSpacing: 7, verticalSpacing: 4) {
            GridRow {
                Image(systemName: state.profileSymbol).foregroundStyle(ActivityPalette.accent).gridColumnAlignment(.center)
                Text(state.profileName).lineLimit(1)
            }
            .font(.title3.weight(.semibold))
            GridRow {
                Image(systemName: state.hostSymbol)
                Text(state.hostName).lineLimit(1)
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
        }
    }
}

/// The band's state as a coloured dot and a word: Live, Searching, out of reach.
struct StatusPill: View {
    let state: DongleStatusAttributes.ContentState
    let stale: Bool

    var body: some View {
        let good = !stale && state.connected && state.bandLive
        let color = good ? ActivityPalette.mint : ActivityPalette.warn
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 6, height: 6)
            Text(stale ? "Open Bandit" : state.connected ? state.bandState : "Out of reach").lineLimit(1)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(color)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(color.opacity(0.14), in: Capsule())
    }
}

struct BatteryLabel: View {
    let battery: Int?
    let charging: Bool

    var body: some View {
        if let battery {
            Label("\(battery)%", systemImage: charging ? "battery.100.bolt" : Self.symbol(battery))
                .monospacedDigit()
                .foregroundStyle(battery <= 15 && !charging ? ActivityPalette.danger : .white)
        } else {
            Label("—", systemImage: "battery.0").foregroundStyle(.secondary)
        }
    }

    static func symbol(_ level: Int) -> String {
        switch level {
        case ..<13: "battery.0"
        case ..<38: "battery.25"
        case ..<63: "battery.50"
        case ..<88: "battery.75"
        default: "battery.100"
        }
    }
}
