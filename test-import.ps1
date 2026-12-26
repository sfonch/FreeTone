$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force target | Out-Null
[IO.File]::WriteAllBytes("$pwd\target\silence.s16",[byte[]]::new(96000))
foreach ($ext in 'wav','mp3','flac','ogg','m4a','aac','aiff','caf') {
    $options = @()
    if ($ext -eq 'ogg') { $options = @('-c:a','libvorbis') }
    ffmpeg -loglevel error -y -f s16le -ar 48000 -ac 1 -i target/silence.s16 @options "target/check.$ext"
    if ($LASTEXITCODE) { throw "Fixture creation failed for $ext" }
}
$env:RUSTFLAGS='-Zcrate-attr=feature(cfg_select)'
cargo +nightly test --release --locked import_formats -- --ignored
if ($LASTEXITCODE) { throw 'Import test failed' }
