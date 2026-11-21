import SwiftUI
import UIKit

/// Bandit's look: iOS's own (grouped lists, system greys) in the Cardputer's colours
/// (firmware/bandit/src/cardputer.rs), so the app and the dongle's screen agree.
enum Theme {
    /// The app's accent: the one picked in Settings › Appearance, else blue.
    static var accent: Color { color(hex: UserDefaults.standard.string(forKey: Appearance.accentKey)) ?? blue }
    static let blue = rgb(0x6094ff)
    static let mint = rgb(0x34d399)
    static let warn = rgb(0xffb840)
    static let danger = rgb(0xff616b)
    static let violet = rgb(0xbf80ff)
    /// The Cardputer's background, which its tinted card is mixed over.
    static let ink = rgb(0x07080d)
    static let card = Color(.secondarySystemGroupedBackground)
    static let background = Color(.systemGroupedBackground)

    /// A colour as the Cardputer's card draws it: `amount` of it over its background (0.22 the
    /// card, 0.45 its edge).
    static func tinted(_ tint: Color, _ amount: Double) -> Color { ink.mix(with: tint, by: amount) }

    /// A colour halfway to white: the Cardputer's labels on its card.
    static func light(_ tint: Color) -> Color { tint.mix(with: .white, by: 0.55) }

    private static func rgb(_ value: UInt32) -> Color {
        Color(red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255, blue: Double(value & 0xFF) / 255)
    }

    /// Colours a profile can carry (`color` in the file), by name in the editor.
    static let profileColors: [(name: String, hex: String)] = [
        ("Blue", "#6194ff"), ("Mint", "#33d9a6"), ("Amber", "#ffb840"), ("Coral", "#ff616b"),
        ("Violet", "#bf80ff"), ("Pink", "#ff7ac6"), ("Sky", "#4cc9f0"), ("Lime", "#a6e05a"),
    ]

    /// `#rrggbb` → a colour (nil for anything else).
    static func color(hex: String?) -> Color? {
        guard var text = hex?.trimmingCharacters(in: .whitespaces), text.hasPrefix("#") else { return nil }
        text.removeFirst()
        guard text.count == 6, let value = UInt32(text, radix: 16) else { return nil }
        return Color(red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255, blue: Double(value & 0xFF) / 255)
    }
}

/// A grouped section outside a List: a title over a rounded card, as a List's would look.
struct Card<Content: View>: View {
    var title: String?
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title {
                Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary).padding(.leading, 4)
            }
            VStack(alignment: .leading, spacing: 12) { content }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.card, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        }
    }
}

struct InfoRow: View {
    let label: String
    let value: String
    var monospaced = false

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(label).foregroundStyle(.secondary)
            Spacer(minLength: 12)
            Text(value)
                .font(monospaced ? .callout.monospaced() : .callout)
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
        }
        .font(.callout)
    }
}

extension View {
    func badgeStyle(_ color: Color) -> some View {
        font(.caption2.weight(.bold))
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(color.opacity(0.18), in: Capsule())
            .foregroundStyle(color)
    }

    func screenBackground() -> some View {
        background(Theme.background.ignoresSafeArea())
    }
}

/// What Settings › Appearance changes (UserDefaults: nothing secret).
enum Appearance {
    static let accentKey = "appearance.accent"
    /// The Dongle tab's card takes the active profile's colour (else the accent's).
    static let glowKey = "appearance.profileGlow"
}

/// A card in a colour, as the Cardputer draws its home card: the colour a fifth of the way over
/// the background, a thin edge of it.
struct TintCard<Content: View>: View {
    var tint: Color
    var cornerRadius: CGFloat = 26
    @ViewBuilder var content: Content

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.tinted(tint, 0.22), in: shape)
            .overlay(shape.strokeBorder(Theme.tinted(tint, 0.45), lineWidth: 1))
    }
}

/// An SF Symbol on a rounded tile of colour, as in iOS's Settings.
struct SymbolTile: View {
    let symbol: String
    var tint: Color
    var size: CGFloat = 36

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.48, weight: .medium))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(tint, in: RoundedRectangle(cornerRadius: size * 0.27, style: .continuous))
    }
}

/// Scales down a little while pressed.
struct PressableStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.96 : 1)
            .animation(.spring(response: 0.25, dampingFraction: 0.7), value: configuration.isPressed)
    }
}

extension Color {
    /// iOS 18's Color.mix, with a plain blend before it.
    func mix(with other: Color, by fraction: Double) -> Color {
        if #available(iOS 18, *) { return mix(with: other, by: fraction, in: .perceptual) }
        let a = UIColor(self).rgba, b = UIColor(other).rgba
        return Color(red: a.r + (b.r - a.r) * fraction, green: a.g + (b.g - a.g) * fraction, blue: a.b + (b.b - a.b) * fraction, opacity: a.a + (b.a - a.a) * fraction)
    }
}

private extension UIColor {
    var rgba: (r: Double, g: Double, b: Double, a: Double) {
        var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        getRed(&r, green: &g, blue: &b, alpha: &a)
        return (r, g, b, a)
    }
}
