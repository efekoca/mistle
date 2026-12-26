param([string]$Exe, [string]$Out)
# The Cozy Box, the escape and the purr on a real Windows desktop, with the sound recorded from the output device.
. $PSScriptRoot/lib.ps1 -Out $Out
$ErrorActionPreference = 'Continue'
$floor = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea.Bottom
$wide = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width
$rest = @(($wide - 30), 200)
function Away { [void][U]::SetCursorPos($rest[0], $rest[1]) }
function Film($name, $seconds) { Start-Process ffmpeg -PassThru -NoNewWindow -RedirectStandardError "$Out\$name.txt" -ArgumentList "-y -f gdigrab -framerate 20 -draw_mouse 1 -t $seconds -i desktop -c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p `"$Out\$name.mp4`"" }
function Hear($name, $seconds) { Start-Process python -PassThru -NoNewWindow -RedirectStandardOutput "$Out\$name.sound.txt" -RedirectStandardError "$Out\$name.sound.err" -ArgumentList "-u $PSScriptRoot\hear.py speaker $seconds `"$Out\$name.wav`"" }
function Heard($p, $name) { [void]$p.WaitForExit(120000); Get-Content "$Out\$name.sound.txt" | ForEach-Object { Write-Host "   $_" }; Get-Content "$Out\$name.sound.err" -Tail 3 | ForEach-Object { Write-Host "   err $_" }; [string](Get-Content "$Out\$name.sound.txt" -Raw) }
# Every object the pointer meets on a line: left, top, width, height.
function Scan($y, $from = 8, $to = ($wide - 8)) {
  $last = ''
  for ($x = $from; $x -lt $to; $x += 9) {
    [void][U]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 45
    $h = [U]::Hit((Agent).Id); if ($h) { $s = $h -join ' '; if ($s -ne $last) { $last = $s; , $h } }
  }
}
# A place on the cat, found by the colour of the fur.
function FindCat { $script:cat = $null; $r = -split [string](python -I $PSScriptRoot\cat.py ($floor - 100) $floor); if ($r.Count -eq 3) { $script:cat = @([int][double]$r[0], [int][double]$r[1]) } }
function Pet($what) { FindCat; Write-Host "   $what cat $cat"; if ($cat) { Click $cat[0] $cat[1]; $true } else { Check $what $false 'no cat'; $false } }
function Look {
  $script:box = $null; $script:cat = $null
  foreach ($h in @(Scan ($floor - 16))) { if ([math]::Abs($h[2] - 92) -le 3 -and $h[3] -le 24) { if (-not $box) { $script:box = @(($h[0] + $h[2] / 2), $floor) } } }
  Away; FindCat; Write-Host "   box $box cat $cat"
}
function Drag($x0, $y0, $x1, $y1) {
  [void][U]::SetCursorPos($x0, $y0); Start-Sleep -Milliseconds 400; [U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 250
  for ($i = 1; $i -le 50; $i++) { [void][U]::SetCursorPos([int]($x0 + ($x1 - $x0) * $i / 50), [int]($y0 + ($y1 - $y0) * $i / 50)); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds 400; [U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200; Away
}
function Click($x, $y) { [void][U]::SetCursorPos([int]$x, [int]$y); Start-Sleep -Milliseconds 300; [U]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 90; [U]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150; Away }
function PutIn { Look; if ($box -and $cat) { Drag $cat[0] $cat[1] ([int]$box[0]) ($floor - 78); $true } else { Check 'put in' $false 'no box or no cat'; $false } }

Away; [Desk]::Set("$pics\first.jpg", 0); Start-Sleep 1
[void][U]::Animate($true); Start-Sleep 1; Check 'animations on' ([U]::Animated())
python -I $PSScriptRoot\hear.py devices
Step 'launch' { Launch; Start-Sleep 3; Get-Process Home -ErrorAction SilentlyContinue | Stop-Process; Check 'launch' ($null -ne (Agent)) (Vitals 'start') }
Step 'settings' {
  foreach ($c in '{"type":"set_density","name":"Light"}', '{"type":"set_wind","name":"Breeze"}', '{"type":"set_cat_enabled","enabled":true}', '{"type":"remove_snowballs","all":true}', '{"type":"set_cozy_box","on":true}', '{"type":"set_cat_purr","on":true}', '{"type":"set_hesper_auto","enabled":false}', '{"type":"set_snowplow_auto","on":false}') { Send $c 0.5 }
  Check 'settings' ($state.cozy_box -eq $true -and $state.cat_purr -eq $true) "box $($state.cozy_box) purr $($state.cat_purr) $($errors -join ';')"
}
Start-Sleep 18; Shot 'desk'
Step 'put in by hand and petted there' {
  $f = Film '1-by-hand' 46; $h = Hear '1-by-hand' 44; Start-Sleep 2; [void](PutIn); Start-Sleep 9; Shot 'in-the-box'; $n = @($box[0], $box[1])
  Click ($n[0] + 6) ($floor - 52); Start-Sleep 2; Click ($n[0] + 6) ($floor - 52); [void]$f.WaitForExit(90000); $t = Heard $h '1-by-hand'; Check 'purrs in the box' ($t -match 'heard')
}
Step 'the snowplow comes' { $f = Film '2-escape' 26; Start-Sleep 2; Send '{"type":"run_snowplow"}' 1; [void]$f.WaitForExit(90000); Shot 'after-plow'; Check 'after the plow' ($null -ne (Agent)) (Vitals 'plow') }
Step 'the box is dragged with the cat in it' {
  Start-Sleep 4; $f = Film '3-drag' 44; if (PutIn) { Start-Sleep 6; $x = [int]$box[0]; $to = if ($x -gt $wide / 2) { $x - 220 } else { $x + 220 }
    Drag ($x - 25) ($floor - 17) $to ($floor - 120); Start-Sleep 4; Drag ($to + 31) ($floor - 48) ($to + $(if ($to -lt $wide / 2) { 150 } else { -120 })) ($floor - 70) }
  [void]$f.WaitForExit(90000)
}
Step 'sitting without a stroke' { Start-Sleep 5; $h = Hear '4-sits' 12; $t = Heard $h '4-sits'; Check 'silent without a stroke' ($t -match 'silence') $t.Trim() }
Step 'petted in the open' { $f = Film '4-pet' 24; $h = Hear '4-pet' 22; Start-Sleep 3; if (Pet 'stroke') { Start-Sleep 2; Click $cat[0] $cat[1] }; [void]$f.WaitForExit(90000); $t = Heard $h '4-pet'; Check 'purrs in the open' ($t -match 'heard') $t.Trim() }
Step 'Hesper pets the cat' { Start-Sleep 3; $f = Film '4-hesper' 75; $h = Hear '4-hesper' 73; Start-Sleep 1; Send '{"type":"invite_hesper"}' 1; [void]$f.WaitForExit(120000); $t = Heard $h '4-hesper'; Check 'purrs for Hesper' ($t -match 'heard') $t.Trim() }
Step 'the snowplow in the middle of a purr' { Start-Sleep 3; $f = Film '4-plow' 26; $h = Hear '4-plow' 24; Start-Sleep 3; [void](Pet 'stroke'); Start-Sleep 2; Send '{"type":"run_snowplow"}' 1; [void]$f.WaitForExit(90000); $t = Heard $h '4-plow'; Check 'the plow ends a purr' ($t -match 'heard') $t.Trim() }
Step 'a call' {
  $m = Start-Process python -PassThru -NoNewWindow -RedirectStandardOutput "$Out\mic.txt" -RedirectStandardError "$Out\mic.err" -ArgumentList "-u $PSScriptRoot\hear.py microphone 24 `"$Out\mic.wav`""; Start-Sleep 5; Get-Content "$Out\mic.txt", "$Out\mic.err"
  $h = Hear '5-call' 10; Start-Sleep 2; [void](Pet 'in a call'); $t = Heard $h '5-call'; Check 'silent during a call' (-not ($t -match 'heard') -and $t -match 'silence') $t.Trim()
  [void]$m.WaitForExit(60000); Start-Sleep 3; $h = Hear '6-after-call' 12; Start-Sleep 2; [void](Pet 'after a call'); $t = Heard $h '6-after-call'; Check 'purrs again after the call' ($t -match 'heard')
}
Step 'paused in the middle' { Start-Sleep 5; $h = Hear '7-paused' 11; Start-Sleep 2; [void](Pet 'before the pause'); Start-Sleep 2; Send '{"type":"set_paused","paused":true}' 0.5; Write-Host '   paused'; [void](Heard $h '7-paused'); Send '{"type":"set_paused","paused":false}' 1 }
function Busy($n) { 1..$n | ForEach-Object { Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile -Command "$t = [datetime]::Now.AddSeconds(16); while ([datetime]::Now -lt $t) { }"' } }
foreach ($ms in 40, 100, 40, 100) {
  $tag = "8-busy-$ms-$(@(Get-ChildItem "$Out\8-busy-$ms-*.wav" -ErrorAction SilentlyContinue).Count)"
  Step "purring on a busy computer with $ms ms" {
    $script:pipe.Send('{"type":"quit"}'); [void](WaitGone); Start-Sleep 1; $env:MISTLE_BUFFER = "$ms"; Launch; Start-Sleep 12; Get-Process Home -ErrorAction SilentlyContinue | Stop-Process
    $h = Hear $tag 15; Start-Sleep 2; $b = Busy (2 * [Environment]::ProcessorCount); Start-Sleep 2; if (Pet 'busy') { Start-Sleep 2; Click $cat[0] $cat[1] }; $t = Heard $h $tag; $b | Stop-Process -ErrorAction SilentlyContinue; Check "purrs with $ms ms" ($t -match 'heard') $t.Trim()
  }
}
$env:MISTLE_BUFFER = $null
Step 'quit and open again' { Look; $was = $box; $script:pipe.Send('{"type":"quit"}'); Check 'quit' (WaitGone); Start-Sleep 1; Launch; Start-Sleep 14; Get-Process Home -ErrorAction SilentlyContinue | Stop-Process; Look; Check 'the box is where it was' ($was -and $box -and [math]::Abs($was[0] - $box[0]) -le 2) "$was -> $box"; Shot 'again' }
Step 'end' { Check 'runs' ($null -ne (Agent)) (Vitals 'end'); $script:pipe.Send('{"type":"quit"}'); Check 'quit again' (WaitGone) }
'--- RESULTS'; $results; $results | Set-Content "$Out\results.txt"
Get-ChildItem "$Out\*.mp4" | ForEach-Object { "$($_.Name) $([int]($_.Length/1KB)) KB" }
Get-ChildItem "$Out\*.err" | Where-Object Length | ForEach-Object { "== $($_.Name)"; Get-Content $_ -Tail 6 }
exit 0
