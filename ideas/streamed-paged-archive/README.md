# Streamed, paged, format-aware archive (idea, 2026-12-18)

Status: an idea from the owner. Not scheduled. A research synthesis will be
added to this folder as `research.md`.

## The idea

An archive that stays compressed and is read **randomly and on the fly**,
not unpacked as a whole:

1. **A table of contents at the level of sub-parts.** The archive's index
   says where each file lives, and also where each logical **sub-part** of
   each file lives: a record, a tile, a function, a tensor layer, a font
   glyph range.
2. **Schemas for concrete formats.** Declarative descriptions (e.g. JSON)
   of the logical and semantic structure of specific formats tell the packer
   how to split a file along meaningful boundaries. They also say which
   codec and which trained dictionary suit each part.
3. **Each part is compressed separately**, so any part can be decompressed
   without touching the others.
4. **Decompression on the fly**, possibly in dedicated hardware: a small DSP
   or a decompression engine between storage (flash) and RAM.
5. **A pool of decompressed memory in RAM** works as a window or cache. The
   running program may access **only that window**, enforced e.g. by an MPU
   on a microcontroller or an MMU elsewhere. Parts are paged in and evicted
   on demand.

The main motivation is to **increase the effective capacity of
microcontrollers**, whose flash and RAM are small, by storing code and data
compressed and paging decompressed parts into a protected RAM window.

## Known building blocks (starting points, to be verified by the research)

- **Random-access compressed containers:** squashfs (Koval's guest images
  already use it), EROFS, the zstd seekable format, multi-block xz with an
  index, BGZF, and ZIP's central directory.
- **Format-aware structure:** Kaitai Struct (declarative `.ksy` schemas for
  binary formats), format-aware recompressors (Lepton/brunsli for JPEG,
  precomp), and zstd trained dictionaries for small blocks.
- **Hardware decompression:** the console SSD-to-RAM decompressors
  (PlayStation 5 Kraken, Xbox BCPack), IBM z15 DFLTCC, Intel QAT, and
  historical examples such as the Game Boy Advance BIOS LZ77 routines.
- **Compressed memory and execute-in-place:** zram/zswap, compressed memory
  in macOS and Windows, IBM CodePack for PowerPC, ESP32 flash XIP through a
  cache MMU, and Cortex-M MPU region protection.

## The central trade-off

Small parts give cheap random access but compress worse. Large parts
compress well but cost latency and RAM to page in. Format schemas (cutting
at logical boundaries) and per-format dictionaries are the levers that are
meant to beat a fixed block size.

## Relation to Koval

Koval knows the target hardware from its profile. It could choose part
sizes, codecs, dictionaries and the window size for a specific device at
build time, and package the archive together with the build.
