# Built-in artwork

SPDX-License-Identifier: GPL-3.0-or-later

Perdeon distributes this collection under the [project license](../../LICENSE) to the extent rights exist.
Each preset is local and can be selected by its stable identifier.

| ID after `perdeon:` | English / Türkçe | Source |
|---|---|---|
| tide | Tide / Gelgit | Minimal layered landscape |
| cove | Cove / Koy | Coastal landscape |
| silk | Silk / İpek | Abstract flowing fabric |
| atrium | Atrium / Atriyum | Architectural study |
| oled | OLED black / OLED siyah | Opaque black, generated locally |
| aurora | Aurora / Kutup | Moving light curtains |
| dusk | Dusk / Gün batımı | Mountains, sun and moving reflections |

Tide, Cove, Silk and Atrium were generated specifically for Perdeon with ChatGPT image generation from text alone.
No stock images, reference photos, people, brands, fonts or external music were supplied. The master images here are
1,672 × 941 JPEGs. Their 192 × 108 previews are derivatives of those same files. The bundle auditor matches the
eight approved image digests in [audit-bundle.py](../../scripts/audit-bundle.py).

The [European terms of use](https://openai.com/policies/eu-terms-of-use/) and the
[services agreement](https://openai.com/policies/services-agreement/) assign output rights to the user or customer
where applicable law allows. Outputs may be similar to other outputs. These terms do not guarantee exclusivity
or that copyright attaches in every jurisdiction. Visual review found no identifiable third-party characters,
marks or text. Keep this provenance with the source when repackaging the collection.

[Original Rust drawing code](../../src/presets.rs) generates the two silent 12-second loops in real time.
It also generates the black poster. The application bundles no encoded movie, third-party clip, audio track,
codec pack or FFmpeg executable. Playback of user media calls separately installed programs. Redistributors
adding a media stack must review its [own license and build options](https://www.ffmpeg.org/legal.html).
