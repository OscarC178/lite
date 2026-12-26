// swift cloud/mac/ocr.swift PICTURE: the words in a picture, a line each (for window.sh).
import AppKit
import Vision
let ask = VNRecognizeTextRequest()
ask.recognitionLevel = .accurate
ask.usesLanguageCorrection = false
try VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1]), options: [:]).perform([ask])
for line in ask.results ?? [] {
    print(line.topCandidates(1).first?.string ?? "")
}
