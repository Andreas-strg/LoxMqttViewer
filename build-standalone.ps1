# Builds the app with trunk and packs CSS, JS and WASM into one HTML file
# (LoxMqttViewer.html) that also works when opened by double-click (file://).
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

trunk build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$utf8 = New-Object System.Text.UTF8Encoding($false)
$js = Get-ChildItem dist -Filter "*.js" | Select-Object -First 1
$wasm = Get-ChildItem dist -Filter "*_bg.wasm" | Select-Object -First 1
$css = Get-ChildItem dist -Filter "*.css" | Select-Object -First 1

$jsText = [IO.File]::ReadAllText($js.FullName, $utf8)
if ($jsText.Contains("</script")) { throw "JS enthaelt '</script' und kann nicht eingebettet werden" }
$cssText = [IO.File]::ReadAllText($css.FullName, $utf8)
$wasmB64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes($wasm.FullName))

$html = @(
    '<!DOCTYPE html>'
    '<html lang="de" data-theme="auto">'
    '<head>'
    '<meta charset="UTF-8" />'
    '<meta name="viewport" content="width=device-width, initial-scale=1" />'
    '<meta name="color-scheme" content="light dark" />'
    '<title>LoxMqttViewer</title>'
    '<script>try { document.documentElement.dataset.theme = JSON.parse(localStorage.getItem("loxmqttviewer.prefs") || "{}").theme || "auto"; } catch (e) {}</script>'
    '<style>'
    $cssText
    '</style>'
    '</head>'
    '<body>'
    '<script type="module">'
    $jsText
    'const wasmBytes = Uint8Array.from(atob("' + $wasmB64 + '"), (c) => c.charCodeAt(0));'
    'await __wbg_init({ module_or_path: wasmBytes });'
    '</script>'
    '</body>'
    '</html>'
) -join "`n"

[IO.File]::WriteAllText((Join-Path $PSScriptRoot "LoxMqttViewer.html"), $html, $utf8)
Write-Host "LoxMqttViewer.html erstellt ($([Math]::Round($html.Length / 1KB)) KB)"
