---
default: patch
area: views
---

When the first or last row or column of a range is deleted, formulas in the whole project add up what is left of it, instead of showing `#REF!`: their ranges are written anew in the other checklists too, and Undo puts them back

<!-- zh-TW -->
刪除範圍的第一或最後一列或欄時，整個專案中的公式會計算剩下的部分，而不再顯示 `#REF!`：其他檢查清單中的範圍也會一併更新，復原時則會還原

<!-- zh-CN -->
删除区域的第一或最后一行或列时，整个项目中的公式会计算剩下的部分，而不再显示 `#REF!`：其他检查清单中的区域也会一并更新，撤销时则会还原
