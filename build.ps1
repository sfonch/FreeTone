$ErrorActionPreference = 'Stop'
$env:RUSTFLAGS='-Zcrate-attr=feature(cfg_select)'
cargo +nightly test --locked --release
if ($LASTEXITCODE) {throw "Tests failed"}
cargo +nightly build --locked --release
if ($LASTEXITCODE) {throw "Build failed"}
$folder='dist/FreeTone.vst3/Contents/x86_64-win'
New-Item -ItemType Directory -Force -Path $folder | Out-Null
Copy-Item target/release/freetone.dll "$folder/FreeTone.vst3"
Copy-Item target/release/FreeTonePicker.exe "$folder/FreeTonePicker.exe"
