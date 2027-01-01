---
default: patch
area: views
---

Work out formulas over many cells as Excel does, such as `=SUMPRODUCT(--ISNUMBER(A1:A9))`, which was 0, and `=AVERAGE(IF(A1:A9="Yes",B1:B9))`, which counted the others as 0

<!-- zh-TW -->

對多個儲存格計算的公式現在與 Excel 一致，例如 `=SUMPRODUCT(--ISNUMBER(A1:A9))` 先前為 0，`=AVERAGE(IF(A1:A9="Yes",B1:B9))` 先前將其他儲存格計為 0

<!-- zh-CN -->

对多个单元格计算的公式现在与 Excel 一致，例如 `=SUMPRODUCT(--ISNUMBER(A1:A9))` 此前为 0，`=AVERAGE(IF(A1:A9="Yes",B1:B9))` 此前将其他单元格计为 0
