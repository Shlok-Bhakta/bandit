import SwiftUI
import UIKit

/// The band: Meta's product render (tools/fetch-band-photo.sh), or tools/render_band.py's. In
/// the app and its Live Activities.
struct BandImage: View {
    let size: CGFloat

    var body: some View {
        let image = UIImage(named: "BandPhoto").map(Image.init(uiImage:)) ?? Image("Band")
        image.resizable().interpolation(.high).scaledToFit().frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
