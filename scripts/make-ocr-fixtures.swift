import AppKit
import ImageIO
import UniformTypeIdentifiers

let vocabulary = [
  "river", "stone", "lamp", "green", "winter", "orange", "table", "silver",
  "cloud", "paper", "garden", "window", "yellow", "mirror", "candle", "forest",
]

struct FixtureError: Error {
  let file: String
}

struct Generator {
  var state: UInt64

  mutating func below(_ limit: Int) -> Int {
    state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
    return Int((state >> 33) % UInt64(limit))
  }

  mutating func line(words: Int, letters: Int) -> String {
    var text = vocabulary[below(vocabulary.count)]
    for _ in 1..<words {
      let word = vocabulary[below(vocabulary.count)]
      if text.count + 1 + word.count > letters { break }
      text += " " + word
    }
    return text
  }
}

struct Canvas {
  let width: Int
  let height: Int
  let context: CGContext

  init(_ width: Int, _ height: Int) throws {
    guard
      let gray = CGColorSpace(name: CGColorSpace.genericGrayGamma2_2),
      let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
        space: gray, bitmapInfo: CGImageAlphaInfo.none.rawValue)
    else { throw FixtureError(file: "canvas") }
    self.width = width
    self.height = height
    self.context = context
    context.setFillColor(gray: 1, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
  }

  func draw(_ text: String, size: CGFloat, x: Int, y: Int) throws {
    let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: size)]
    let string = text as NSString
    let box = string.size(withAttributes: attributes)
    if CGFloat(x) + box.width > CGFloat(width) { throw FixtureError(file: "line too long") }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    string.draw(
      at: CGPoint(x: CGFloat(x), y: CGFloat(height - y) - box.height), withAttributes: attributes)
    NSGraphicsContext.current = nil
  }

  func write(_ name: String, to folder: URL) throws {
    let file = folder.appendingPathComponent(name + ".png")
    guard
      let image = context.makeImage(),
      let target = CGImageDestinationCreateWithURL(
        file as CFURL, UTType.png.identifier as CFString, 1, nil)
    else { throw FixtureError(file: name) }
    CGImageDestinationAddImage(target, image, nil)
    if !CGImageDestinationFinalize(target) { throw FixtureError(file: name) }
  }
}

func textPage(_ lines: [String], size: CGFloat, width: Int, height: Int) throws -> Canvas {
  let canvas = try Canvas(width, height)
  for (index, line) in lines.enumerated() {
    try canvas.draw(line, size: size, x: 40, y: 30 + index * Int(size * 2))
  }
  return canvas
}

func columnsPage() throws -> Canvas {
  let canvas = try Canvas(1_200, 400)
  let rows = [
    ("Morning train", "Evening boat"), ("Copper kettle", "Wooden spoon"),
    ("Northern harbour", "Southern valley"), ("Quiet library", "Crowded market"),
  ]
  for (index, row) in rows.enumerated() {
    try canvas.draw(row.0, size: 28, x: 40, y: 40 + index * 80)
    try canvas.draw(row.1, size: 28, x: 680, y: 40 + index * 80)
  }
  return canvas
}

func noisePage() throws -> Canvas {
  let canvas = try Canvas(320, 240)
  guard let data = canvas.context.data else { throw FixtureError(file: "noise") }
  let pixels = data.bindMemory(to: UInt8.self, capacity: 320 * 240)
  var generator = Generator(state: 3)
  for index in 0..<(320 * 240) { pixels[index] = UInt8(generator.below(256)) }
  return canvas
}

func stripPage() throws -> Canvas {
  let canvas = try Canvas(10_000, 400)
  var generator = Generator(state: 5)
  for y in [60, 220] {
    try canvas.draw(generator.line(words: 60, letters: 290), size: 64, x: 40, y: y)
  }
  return canvas
}

func densePage() throws -> Canvas {
  let canvas = try Canvas(2_048, 2_048)
  var generator = Generator(state: 7)
  for row in 0..<100 {
    for column in 0..<3 {
      try canvas.draw(
        generator.line(words: 12, letters: 84), size: 13, x: 20 + column * 680, y: 20 + row * 20)
    }
  }
  return canvas
}

func seamPage(width: Int, height: Int, margin: Int) throws -> Canvas {
  let canvas = try Canvas(width, height)
  var generator = Generator(state: 11)
  for y in stride(from: margin, through: height - 34, by: 44) {
    let words = 3 + generator.below(width / 70)
    let line = generator.line(words: words, letters: (width - 2 * margin) / 13)
    try canvas.draw(line, size: 26, x: margin, y: y)
  }
  return canvas
}

let folder = URL(
  fileURLWithPath: CommandLine.arguments.dropFirst().first
    ?? "crates/glintshot-platform/tests/fixtures/ocr")

let latin = [
  "The quick brown fox jumps over the lazy dog", "Invoice 2048 for 315 green lamps",
  "Meeting at noon in the garden room",
]
let turkish = ["İstanbul ve ısparta güzel şehirler", "İZMİR IĞDIR İĞNE"]

try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
try textPage(latin, size: 28, width: 900, height: 240).write("latin", to: folder)
try columnsPage().write("columns", to: folder)
try textPage(turkish, size: 40, width: 1_300, height: 320).write("turkish", to: folder)
try Canvas(800, 600).write("blank", to: folder)
try noisePage().write("noise", to: folder)
try stripPage().write("strip-10000x400", to: folder)
try densePage().write("dense-2048", to: folder)
try seamPage(width: 2_880, height: 2_600, margin: 0).write("seam-2880x2600", to: folder)
try seamPage(width: 5_120, height: 700, margin: 5).write("seam-5120x700", to: folder)
try textPage(["GLINTSECRET"], size: 16, width: 320, height: 80).write("word-16", to: folder)
try textPage(["GLINTSECRET"], size: 24, width: 320, height: 100).write("word-24", to: folder)
