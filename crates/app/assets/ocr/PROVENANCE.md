# ocrs OCR models

These weights are redistributed with Slide so OCR can run offline. They are not Cargo
dependencies.

- Creator: Robert Knight / [ocrs](https://github.com/robertknight/ocrs)
- Sources, retrieved 2026-12-23:
  - `text-detection.onnx` — https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx
  - `text-recognition.onnx` — https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx
- License: CC-BY-SA-4.0 (HierText training data). See
  https://creativecommons.org/licenses/by-sa/4.0/
- Changes: none. Files are byte-identical to the upstream ONNX artifacts.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `text-detection.onnx` | 2,499,479 | `a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe` |
| `text-recognition.onnx` | 9,713,177 | `86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5` |

The default recognition alphabet is ASCII. Accented Latin letters are outside this first slice.
