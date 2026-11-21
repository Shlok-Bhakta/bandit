import ActivityKit
import SwiftUI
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
        } dynamicIsland: { _ in
            // Lock Screen only: nothing in the Dynamic Island (ActivityKit asks for its views, so
            // they're empty).
            DynamicIsland {
                DynamicIslandExpandedRegion(.center) { EmptyView() }
            } compactLeading: {
                EmptyView()
            } compactTrailing: {
                EmptyView()
            } minimal: {
                EmptyView()
            }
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
            HStack(spacing: 8) {
                StatusDot(state: state, stale: stale)
                BatteryLabel(battery: state.battery, charging: state.charging).font(.headline)
            }
        }
        .padding(.vertical, 14)
        .padding(.horizontal, 16)
        .foregroundStyle(.white)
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

/// The band's state as a coloured dot (green: live, amber: not), or a symbol when the dongle is out
/// of reach or Bandit hasn't updated it in a while; VoiceOver reads the word.
struct StatusDot: View {
    let state: DongleStatusAttributes.ContentState
    let stale: Bool

    var body: some View {
        Group {
            if stale {
                Image(systemName: "clock.badge.exclamationmark").foregroundStyle(ActivityPalette.warn)
            } else if !state.connected {
                Image(systemName: "antenna.radiowaves.left.and.right.slash").foregroundStyle(ActivityPalette.warn)
            } else {
                Circle().fill(state.bandLive ? ActivityPalette.mint : ActivityPalette.warn).frame(width: 9, height: 9)
            }
        }
        .font(.subheadline.weight(.semibold))
        .accessibilityLabel(stale ? "Not updating: open Bandit" : state.connected ? state.bandState : "Out of reach")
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
