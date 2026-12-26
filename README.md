# FreeTone

Edit the pitch and timing of a solo vocal in a piano roll. FreeTone detects notes in your recording and draws the singer’s pitch curve inside each one. Drag a syllable into time, tune a single note, or smooth a whole phrase.

**[Download FreeTone for Windows](https://github.com/sfonch/FreeTone/releases/latest/download/FreeTone-Windows-x64.zip)** · [Releases](https://github.com/sfonch/FreeTone/releases) · [Руководство на русском](README.ru.md)

![FreeTone showing a vocal waveform, detected notes and their pitch curves](docs/freetone.png)

## Install

1. Extract the release ZIP. Copy the **entire** `FreeTone.vst3` folder to `C:\Program Files\Common Files\VST3\`.
2. Restart your DAW and rescan VST3 plugins. In FL Studio, load FreeTone on the mixer insert that receives your vocal.
3. Place it before delay and reverb. A single, isolated voice gives the most reliable pitch detection.

Keep `FreeTonePicker.exe` inside the plugin folder. It opens the Windows file dialogs in a separate process. The GitHub source archives do not include the compiled plugin.

## Tune your first phrase

**Already have an audio file?** Click **Import**, choose the recording and set its start time. FreeTone analyzes it without waiting for playback. The imported audio replaces the track input for that interval.

**Working directly in your DAW?** Turn looping off and move the playhead just before the phrase. Click **Capture**, play the phrase once with the editor open, then click **Stop** in FreeTone. Starting a new capture clears the previous take and its edits.

| What you want to do | How to do it |
| --- | --- |
| Change pitch | Drag the middle of a note vertically. Hold **Shift** for fine adjustments. |
| Move a syllable | Drag the middle horizontally. The initial drag direction locks the axis. |
| Change duration | Drag either edge. Close neighbors may shorten or lengthen to make room. |
| Split a note | Right-click the note or waveform. |
| Reset an edit | Double-click the middle for pitch or an edge for duration. |
| Undo a split, move or stretch | Press **Ctrl+Z** or click **Undo**. The editor keeps four audio edits per session. |
| Listen from a specific point | Stop the DAW, click the ruler to seek and press **Space** in the editor. |

### Keep the vibrato

Try **Center** at 70%, **Flatten** at 0% and **Transition** at 25 ms. Center pulls unedited notes toward the nearest semitone. Raise Flatten to reduce drift and vibrato within notes. Transition eases the correction near note boundaries. Use **Bypass** during DAW playback to compare.

### Export the take

Click **Export** to save the edited take as a **stereo 32-bit float WAV** at its original sample rate. The file starts at the first sample of the take, without leading project silence. Place it at the original start time to align it with the session. Downstream mixer effects are excluded.

## Compatibility and limits

- **Host** — Windows x64, OpenGL and a VST3 host that reports transport position. Internal preview requires the host to keep processing audio while stopped.
- **Files** — mono or stereo WAV, FLAC, MP3, Ogg Vorbis, M4A, AAC-LC, AIFF and CAF with a supported codec. Pitch detection uses the left channel. WAV and FLAC are best for precise alignment.
- **Sound** — overlapping voices, noise and large pitch shifts can produce artifacts. Leave room in your arrangement if you extend the last note.
- **Projects** — the plugin stores recorded audio and edits in its state. Long takes increase memory use and project size.

## Build from source

Use PowerShell on Windows with Rust nightly and the MSVC x64 build tools. Tested with `rustc 1.95.0-nightly (838709580)`.

```powershell
.\build.ps1
```

The script tests the project and builds the plugin and file picker in `dist/FreeTone.vst3`. Run `.\test-import.ps1` with FFmpeg installed to test audio formats. FFmpeg is only needed for these tests.

[Report a bug](https://github.com/sfonch/FreeTone/issues/new) with your DAW version, sample rate and steps to reproduce it.
