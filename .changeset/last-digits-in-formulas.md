---
default: patch
area: views
---

Go by 15 digits in more formulas, as Excel does: `=INT(4.35*100)` is 435 and not 434, `=0.1+0.2&""` is 0.3, `=TEXT(2.675,"0.00")` is 2.68, `=LEFT(A1,(0.1+0.7)*10)` has 8 letters, and equal amounts leave no difference for `COUNTIF` to find

<!-- zh-TW -->

更多公式現在與 Excel 一樣以 15 位數字計算：`=INT(4.35*100)` 為 435 而非 434，`=0.1+0.2&""` 為 0.3，`=TEXT(2.675,"0.00")` 為 2.68，`=LEFT(A1,(0.1+0.7)*10)` 取 8 個字元，相等的金額相減也不再留下會被 `COUNTIF` 找到的差額

<!-- zh-CN -->

更多公式现在与 Excel 一样以 15 位数字计算：`=INT(4.35*100)` 为 435 而非 434，`=0.1+0.2&""` 为 0.3，`=TEXT(2.675,"0.00")` 为 2.68，`=LEFT(A1,(0.1+0.7)*10)` 取 8 个字符，相等的金额相减也不再留下会被 `COUNTIF` 找到的差额
