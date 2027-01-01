# Has Excel work out cases.txt again and writes what it says to answers.txt. The test is
# ../../excel.rs; it needs no Excel. Run this after a change to cases.txt, on a PC with Excel 365
# whose regional settings are Greek (the cells that are typed "in Greece" are read by them):
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File crates/project/tests/fixtures/excel/renew.ps1
#
# It works in a hidden Excel of its own, saves no workbook and leaves others that are open alone.
#
# An answer is `n` and a number, `t` and a text, `b` and TRUE or FALSE, `e` and an error, or `x` if
# Excel does not take what was typed. After a typed number comes `date` or `percent` if the cell is
# shown as that.

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$utf8 = New-Object System.Text.UTF8Encoding($false)
$plain = [Globalization.CultureInfo]::InvariantCulture
$lines = [IO.File]::ReadAllText("$here\cases.txt", $utf8).Replace("`r", '').Split("`n")
$out = New-Object System.Collections.Generic.List[string]
$errors = @{
    -2146826288 = '#NULL!'; -2146826281 = '#DIV/0!'; -2146826273 = '#VALUE!'; -2146826265 = '#REF!'
    -2146826259 = '#NAME?'; -2146826252 = '#NUM!'; -2146826246 = '#N/A'; -2146826243 = '#SPILL!'
    -2146826238 = '#CALC!'
}

# PowerShell asks Excel for formats in the language of the PC: these ask in English.
$english = [Globalization.CultureInfo]::GetCultureInfo("en-US")
function Set-Format($cell, $format) {
    $set = [Reflection.BindingFlags]::SetProperty
    [void]$cell.GetType().InvokeMember("NumberFormat", $set, $null, $cell, @($format), $english)
}
function Get-Format($cell) {
    $get = [Reflection.BindingFlags]::GetProperty
    return [string]$cell.GetType().InvokeMember("NumberFormat", $get, $null, $cell, $null, $english)
}

function Get-Answer($value) {
    if ($null -eq $value) { return 't ' }
    if ($value -is [bool]) { if ($value) { return 'b TRUE' } else { return 'b FALSE' } }
    if ($value -is [int]) {
        if ($errors.ContainsKey($value)) { return 'e ' + $errors[$value] }
        return "e $value"
    }
    if ($value -is [double]) { return 'n ' + $value.ToString('G17', $plain) }
    return "t " + ([string]$value).Replace("`t", "\t").Replace("`n", "\n")
}

# What a formula or an entry gives, from row 1 of column `column`. `local` is how it is typed here.
function Set-Column($sheet, $column, $texts, [bool]$local) {
    $refused = @{}
    for ($from = 0; $from -lt $texts.Count; $from += 100) {
        $many = [Math]::Min(100, $texts.Count - $from)
        $block = New-Object 'object[,]' $many, 1
        for ($i = 0; $i -lt $many; $i++) { $block[$i, 0] = $texts[$from + $i] }
        $range = $sheet.Range("$column$($from + 1):$column$($from + $many)")
        try {
            if ($local) { $range.Formula2Local = $block } else { $range.Formula2 = $block }
        } catch {
            for ($i = $from; $i -lt $from + $many; $i++) {
                $cell = $sheet.Range("$column$($i + 1)")
                try {
                    if ($local) { $cell.Formula2Local = $texts[$i] } else { $cell.Formula2 = $texts[$i] }
                } catch { $refused[$i] = $true; [void]$cell.ClearContents() }
            }
        }
    }
    return $refused
}

function Get-Column($sheet, $column, $count) {
    $held = $sheet.Range("${column}1:$column$($count + 1)").Value2
    $values = New-Object object[] $count
    for ($i = 0; $i -lt $count; $i++) { $values[$i] = $held[($i + 1), 1] }
    return , $values
}

$before = @(Get-Process EXCEL -ErrorAction SilentlyContinue | ForEach-Object Id)
$excel = New-Object -ComObject Excel.Application
$own = @(Get-Process EXCEL | ForEach-Object Id | Where-Object { $before -notcontains $_ })
try {
    $excel.Visible = $false
    $excel.DisplayAlerts = $false
    $decimal = [string]$excel.International(3)
    $group = [string]$excel.International(4)
    if ($decimal -ne ',' -or $group -ne '.' -or $excel.International(32) -ne 1) {
        throw 'The regional settings are not Greek.'
    }
    $book = $excel.Workbooks.Add()
    $excel.Calculation = -4135

    # The sheets with their cells, then the formulas: these can take from any sheet.
    $sections = @()
    $section = $null
    foreach ($line in $lines) {
        if ($line.StartsWith('## ')) {
            $section = @{ name = $line.Substring(3); cells = @(); asked = New-Object System.Collections.ArrayList }
            $sections += $section
        } elseif ($null -eq $section -or $line -eq '') {
            continue
        } elseif ($section.name.StartsWith('calc ') -and -not $line.StartsWith('=')) {
            $section.cells += $line
        } else {
            [void]$section.asked.Add($line)
        }
    }
    foreach ($section in $sections) {
        $sheet = $book.Worksheets.Add()
        $section.sheet = $sheet
        if ($section.name.StartsWith('calc ')) { $sheet.Name = $section.name.Substring(5) }
        foreach ($line in $section.cells) {
            $at = $line.IndexOf(': ')
            $cell = $sheet.Range($line.Substring(0, $at))
            $text = $line.Substring($at + 2)
            $number = 0.0
            $style = [Globalization.NumberStyles]'AllowLeadingSign, AllowDecimalPoint'
            if ($text.StartsWith('=')) {
                $cell.Formula2 = $text
            } elseif ($text -ceq 'TRUE' -or $text -ceq 'FALSE') {
                $cell.Formula2 = $text
            } elseif ($text -match '^\d{4}-\d\d-\d\d$') {
                Set-Format $cell 'dd/mm/yyyy'
                $cell.Value2 = [DateTime]::ParseExact($text, 'yyyy-MM-dd', $plain).ToOADate()
            } elseif ($text -match '^(-?[\d.]+)%$') {
                Set-Format $cell '0%'
                $cell.Value2 = [double]::Parse($Matches[1] + 'e-2', $plain)
            } elseif ([double]::TryParse($text, $style, $plain, [ref]$number)) {
                $cell.Value2 = $number
            } elseif ($text.StartsWith("'")) {
                $cell.Formula2 = $text
            } else {
                $cell.Formula2 = "'" + $text
            }
        }
    }
    foreach ($section in $sections) {
        $sheet = $section.sheet
        $asked = $section.asked
        $count = $asked.Count
        $name = $section.name
        $out.Add("## $name")
        if ($name -eq 'shown') {
            $sheet.Range('A:A').ColumnWidth = 250
            for ($i = 0; $i -lt $count; $i++) {
                $number, $shape = $asked[$i].Split("`t")
                $kind, $decimals = $shape.Split(' ')
                $zeros = if ([int]$decimals -gt 0) { '.' + ('0' * [int]$decimals) } else { '' }
                $cell = $sheet.Range("A$($i + 1)")
                Set-Format $cell $(switch ($kind) {
                    'general' { 'General' }
                    'number' { "#,##0$zeros" }
                    'percent' { "#,##0$zeros%" }
                    'date' { 'dd/mm/yyyy' }
                })
                $cell.Value2 = [double]::Parse($number, $plain)
                $text = [string]$cell.Text
                if ($kind -ne 'date') {
                    $text = $text.Replace($group, "`0").Replace($decimal, '.').Replace("`0", ',')
                }
                $out.Add("$($asked[$i])`tt $text")
            }
        } elseif ($name.StartsWith('typed ')) {
            $local = $name -eq 'typed GR'
            $refused = Set-Column $sheet 'A' $asked $local
            $excel.Calculate()
            $values = Get-Column $sheet 'A' $count
            for ($i = 0; $i -lt $count; $i++) {
                $answer = if ($refused[$i]) { 'x' } else { Get-Answer $values[$i] }
                if ($answer.StartsWith('n ')) {
                    $format = Get-Format ($sheet.Range("A$($i + 1)"))
                    if ($format.Contains('%')) { $answer += ' percent' }
                    elseif (($format -replace '\[.*?\]|".*?"') -match '[dmyh]') { $answer += ' date' }
                }
                $out.Add("$($asked[$i])`t$answer")
            }
        } else {
            # What gives more than one value finds no room for them.
            $sheet.Range("K1:K$($count + 1)").Value2 = 'x'
            $sheet.Range("J$($count + 1)").Value2 = 'x'
            $refused = Set-Column $sheet 'J' $asked ($name -eq 'calc GREEK')
            $excel.Calculate()
            $values = Get-Column $sheet 'J' $count
            for ($i = 0; $i -lt $count; $i++) {
                $answer = if ($refused[$i]) { 'x' } else { Get-Answer $values[$i] }
                if ($name -eq 'calc DECIMALS' -and $answer.StartsWith('t ')) {
                    $answer = $answer -replace "(?<=\d)$([regex]::Escape($decimal))(?=\d|x|$)", '.'
                }
                $out.Add("$($asked[$i])`t$answer")
            }
        }
    }
    [IO.File]::WriteAllText("$here\answers.txt", ($out -join "`n") + "`n", $utf8)
    "$($out.Count) lines from Excel $($excel.Version) build $($excel.Build)"
} finally {
    if ($book) { $book.Close($false) }
    $excel.Quit()
    Remove-Variable sheet, cell, range, section, sections, book, excel -ErrorAction SilentlyContinue
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()
    # Only the one that was started here.
    foreach ($id in $own) {
        $left = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($left -and -not $left.WaitForExit(15000)) { Stop-Process -Id $id -Force -Confirm:$false }
    }
}
