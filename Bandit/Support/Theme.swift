import SwiftUI
import UIKit

/// Bandit's look: iOS's own (grouped lists, Liquid Glass) over a Catppuccin Mocha backdrop, in
/// the Cardputer's colours (firmware/bandit/src/cardputer.rs) so the app and the dongle's screen
/// agree.
enum Theme {
    /// The app's one accent: the Cardputer's blue.
    static let accent = blue
    static let blue = rgb(0x6094ff)
    static let mint = rgb(0x34d399)
    static let warn = rgb(0xffb840)
    static let danger = rgb(0xff616b)
    static let violet = rgb(0xbf80ff)
    /// The Cardputer's background, which its tinted card is mixed over.
    static let ink = rgb(0x07080d)
    static let card = Color(.secondarySystemGroupedBackground)

    /// Catppuccin Mocha (catppuccin.com/palette).
    enum Mocha {
        static let crust = rgb(0x11111b), mantle = rgb(0x181825), base = rgb(0x1e1e2e)
        static let mauve = rgb(0xcba6f7), blue = rgb(0x89b4fa), sapphire = rgb(0x74c7ec)
        static let teal = rgb(0x94e2d5), pink = rgb(0xf5c2e7), lavender = rgb(0xb4befe)
    }

    /// A colour as the Cardputer's card draws it: `amount` of it over its background (0.22 the
    /// card, 0.45 its edge).
    static func tinted(_ tint: Color, _ amount: Double) -> Color { ink.mix(with: tint, by: amount) }

    /// A colour halfway to white: the Cardputer's labels on its card.
    static func light(_ tint: Color) -> Color { tint.mix(with: .white, by: 0.55) }

    fileprivate static func rgb(_ value: UInt32) -> Color {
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

    /// The backdrop behind a screen (a List's or Form's own background hidden).
    func screenBackground() -> some View {
        scrollContentBackground(.hidden).background(Backdrop().ignoresSafeArea())
    }

    /// Liquid Glass in `shape` (a material before iOS 26), tinted.
    @ViewBuilder func glass(_ tint: Color? = nil, in shape: some Shape = RoundedRectangle(cornerRadius: 22, style: .continuous), interactive: Bool = false) -> some View {
        if #available(iOS 26, *) {
            let glass = tint.map { Glass.regular.tint($0.opacity(0.32)) } ?? .regular
            glassEffect(interactive ? glass.interactive() : glass, in: shape)
        } else {
            background(tint.map { AnyShapeStyle(Theme.tinted($0, 0.22)) } ?? AnyShapeStyle(.regularMaterial), in: shape)
        }
    }

    /// A glass button (bordered before iOS 26); `prominent` fills it with the tint.
    @ViewBuilder func glassButton(prominent: Bool = false) -> some View {
        if #available(iOS 26, *) {
            if prominent { buttonStyle(.glassProminent) } else { buttonStyle(.glass) }
        } else {
            if prominent { buttonStyle(.borderedProminent) } else { buttonStyle(.bordered) }
        }
    }
}

/// Catppuccin Mocha's dark base with its colours glowing faintly in from the corners: what the
/// glass shows through. Still: it doesn't move.
struct Backdrop: View {
    var body: some View {
        let m = Theme.Mocha.self
        let dim = { (color: Color, amount: Double) in m.crust.mix(with: color, by: amount) }
        if #available(iOS 18, *) {
            MeshGradient(width: 3, height: 3, points: [
                [0, 0], [0.5, 0], [1, 0],
                [0, 0.45], [0.55, 0.5], [1, 0.4],
                [0, 1], [0.5, 1], [1, 1],
            ], colors: [
                dim(m.mauve, 0.34), dim(m.lavender, 0.16), dim(m.blue, 0.3),
                dim(m.base, 0.9), m.crust, dim(m.sapphire, 0.14),
                dim(m.pink, 0.12), dim(m.teal, 0.14), m.crust,
            ])
        } else {
            LinearGradient(colors: [dim(m.mauve, 0.3), m.crust, dim(m.teal, 0.12)], startPoint: .topLeading, endPoint: .bottomTrailing)
        }
    }
}

/// A card in a colour: tinted Liquid Glass, as the Cardputer's home card is tinted with the
/// profile's colour (the colour a fifth of the way over its background before iOS 26).
struct TintCard<Content: View>: View {
    var tint: Color
    var cornerRadius: CGFloat = 28
    @ViewBuilder var content: Content

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .glass(tint, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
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
