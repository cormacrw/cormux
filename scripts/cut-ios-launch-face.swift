// Cuts the head out of the iPhone app icon for the launch screen, and prints the yellow
// it sits on. Run again after the icon changes:
//
//     swift scripts/cut-ios-launch-face.swift
//
// It writes LaunchFace.imageset at 1x, 2x and 3x, and the launch screen shows it at its
// own size: `pointWidth` points wide.
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let assets = "ios/Cormux/Assets.xcassets"
let iconPath = "\(assets)/AppIcon.appiconset/icon-1024.png"
let outDir = "\(assets)/LaunchFace.imageset"
let pointWidth = 160.0

guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: iconPath) as CFURL, nil),
      let icon = CGImageSourceCreateImageAtIndex(source, 0, nil)
else { fatalError("Can't read \(iconPath); run this from the repo root") }

let w = icon.width, h = icon.height
let srgb = CGColorSpace(name: CGColorSpace.sRGB)!
var px = [UInt8](repeating: 0, count: w * h * 4)
CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: srgb,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    .draw(icon, in: CGRect(x: 0, y: 0, width: w, height: h))

func clamp(_ v: Double) -> Double { min(1, max(0, v)) }

/// How sure we are that a pixel is the icon's yellow: saturated, bright, hue 30–55°.
/// The hair (tan, less saturated), skin and the earpiece's light all score 0.
func background(_ i: Int) -> Double {
    let r = Double(px[i]) / 255, g = Double(px[i + 1]) / 255, b = Double(px[i + 2]) / 255
    let mx = max(r, g, b), mn = min(r, g, b)
    guard mx > 0, mx - mn > 0.001, mx == r else { return 0 }
    let s = (mx - mn) / mx
    let hue = 60 * ((g - b) / (mx - mn))
    guard hue > 28, hue < 56 else { return 0 }
    return clamp((s - 0.70) / 0.12) * clamp((mx - 0.85) / 0.08)
}

// Flood the yellow in from a ring inside the icon's rounded corners, so nothing yellow
// inside the head (the earpiece light) is taken.
var isBackground = [Bool](repeating: false, count: w * h)
var stack: [Int] = []
let margin = 60
for x in margin..<(w - margin) { stack += [margin * w + x, (h - margin - 1) * w + x] }
for y in margin..<(h - margin) { stack += [y * w + margin, y * w + w - margin - 1] }
while let p = stack.popLast() {
    if isBackground[p] || background(p * 4) < 0.5 { continue }
    isBackground[p] = true
    let x = p % w, y = p / w
    if x > 0 { stack.append(p - 1) }
    if x < w - 1 { stack.append(p + 1) }
    if y > 0 { stack.append(p - w) }
    if y < h - 1 { stack.append(p + w) }
}
// Everything outside the ring is background too.
for y in 0..<h {
    for x in 0..<w where x < margin || y < margin || x >= w - margin || y >= h - margin {
        isBackground[y * w + x] = true
    }
}

// The launch colour: the average yellow in the band around the head.
var sum = (0.0, 0.0, 0.0), count = 0.0
for y in 0..<h {
    for x in 0..<w where isBackground[y * w + x] {
        let d = hypot(Double(x - w / 2), Double(y - h / 2))
        guard d > 380, d < 470 else { continue }
        let i = (y * w + x) * 4
        sum.0 += Double(px[i]); sum.1 += Double(px[i + 1]); sum.2 += Double(px[i + 2]); count += 1
    }
}
let yellow = (sum.0 / count, sum.1 / count, sum.2 / count)

// Alpha: 0 in the background, softened along the head's edge by how yellow the pixel is.
var out = [UInt8](repeating: 0, count: w * h * 4)
var minX = w, minY = h, maxX = 0, maxY = 0
for y in 0..<h {
    for x in 0..<w {
        let p = y * w + x
        if isBackground[p] { continue }
        var nearEdge = false
        for dy in -2...2 {
            for dx in -2...2 {
                let nx = x + dx, ny = y + dy
                if nx >= 0, ny >= 0, nx < w, ny < h, isBackground[ny * w + nx] { nearEdge = true }
            }
        }
        let a = nearEdge ? 1 - background(p * 4) : 1
        let i = p * 4
        for c in 0..<3 { out[i + c] = UInt8(Double(px[i + c]) * a) }
        out[i + 3] = UInt8(255 * a)
        if a > 0.02 { minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y) }
    }
}

// A square crop centred on the head, with a little room.
let side = max(maxX - minX, maxY - minY) + 16
let crop = CGRect(x: (minX + maxX - side) / 2, y: (minY + maxY - side) / 2, width: side, height: side)
let cut = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                    space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    .makeImage()!.cropping(to: crop)!

try? FileManager.default.createDirectory(atPath: outDir, withIntermediateDirectories: true)
var images: [String] = []
for scale in 1...3 {
    let size = Int(pointWidth) * scale
    let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                        space: srgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.interpolationQuality = .high
    ctx.draw(cut, in: CGRect(x: 0, y: 0, width: size, height: size))
    let name = "face@\(scale)x.png"
    let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: "\(outDir)/\(name)") as CFURL,
                                               UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
    CGImageDestinationFinalize(dest)
    images.append(#"{"filename":"\#(name)","idiom":"universal","scale":"\#(scale)x"}"#)
}
try! #"{"images":[\#(images.joined(separator: ","))],"info":{"author":"xcode","version":1}}"#
    .appending("\n").write(toFile: "\(outDir)/Contents.json", atomically: true, encoding: .utf8)

print(String(format: "Launch yellow: #%02X%02X%02X", Int(yellow.0.rounded()), Int(yellow.1.rounded()), Int(yellow.2.rounded())))
print("Head crop: \(crop) of the \(w)px icon")
