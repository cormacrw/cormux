import ImageIO
import UIKit

/// Image bytes made into pictures no bigger than they're shown, decoded off the main actor.
/// `UIImage(data:)` decodes nothing until the picture is first drawn, and then decodes all of
/// it, on the main thread, for a tile a fraction of its size.
enum ImageDecoding {
    /// A picture that covers a `side`-pixel square when scaled to fill it: its short edge is
    /// `side` pixels, or the image's own if that's smaller.
    nonisolated static func filling(_ data: Data, side: Int) async -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        var longest = side
        if let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
           let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.doubleValue,
           let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.doubleValue,
           width > 0, height > 0 {
            let long = max(width, height)
            let short = min(width, height)
            longest = Int(min(long, (Double(side) * long / short).rounded(.up)))
        }
        return thumbnail(source, maxPixelSize: longest)
    }

    /// A picture whose longest edge is at most `maxPixelSize`.
    nonisolated static func fitting(_ data: Data, maxPixelSize: Int) async -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return UIImage(data: data) }
        return thumbnail(source, maxPixelSize: maxPixelSize) ?? UIImage(data: data)
    }

    private static func thumbnail(_ source: CGImageSource, maxPixelSize: Int) -> UIImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            // Decoded now, here, rather than when it's first drawn.
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, maxPixelSize),
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        return UIImage(cgImage: image)
    }
}
