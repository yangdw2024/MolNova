# MolNova `.mnov` v1 Binary Cache Format Specification (P4-01)

## 1. Design Principles
- **Explicit Wire Encoding**: Every field is encoded explicitly in **Little-Endian (`LE`)** byte order via fixed byte offsets. Raw Rust `struct` memory casting (`transmute` / host-endian dumps) is strictly prohibited.
- **64-bit Checked Bounds**: All file offsets and section sizes use `u64` with checked arithmetic (`checked_add` / `checked_mul`) to guarantee zero integer overflow or OOM from malformed inputs.
- **Fail-Closed Integrity**: Every payload, tile, and sidecar is protected by IEEE 802.3 **CRC32**. Truncated files, bad CRC32, unrecognized major versions, unsupported endianness, and out-of-order/overlapping offsets are rejected immediately.

## 2. File Header Layout (Fixed 160 Bytes)

| Offset | Size | Type | Field | Description |
| :--- | :---: | :--- | :--- | :--- |
| `0..8` | 8 | `[u8; 8]` | `magic` | Exact bytes `"MNOV\0\0\0\0"` |
| `8..10` | 2 | `u16 LE` | `major_version` | Must be `1` (unknown major versions rejected) |
| `10..12` | 2 | `u16 LE` | `minor_version` | Minor compatible revision (`0`) |
| `12..16` | 4 | `u32 LE` | `tile_size` | Target atoms per tile (default `4096`) |
| `16..24` | 8 | `u64 LE` | `atom_count` | Total authoritative atom count (`0..10^8+`) |
| `24..32` | 8 | `u64 LE` | `tile_count` | Number of tiles in directory |
| `32..36` | 4 | `u32 LE` | `payload_crc32` | IEEE 802.3 CRC32 over payload |
| `36..37` | 1 | `u8` | `endian_tag` | `1` = Little-Endian (`0` legacy LE accepted; others rejected) |
| `37..40` | 3 | `[u8; 3]` | `reserved` | Zero-padded |
| `40..48` | 8 | `u64 LE` | `hot_offset` | Byte offset of hot 8B tile section |
| `48..56` | 8 | `u64 LE` | `cold_offset` | Byte offset of cold precise f64 section |
| `56..64` | 8 | `[u8; 8]` | `reserved2` | Zero-padded (future sidecar table offset) |
| `64..128` | 64 | `[u8; 64]` | `source_sha256` | ASCII hex SHA-256 of authoritative source file |
| `128..160` | 32 | `[u8; 32]` | `reserved3` | Zero-padded |

## 3. Tile Directory Entry Layout (Fixed 48 Bytes / Tile)
- `tile_id (u32 LE)`, `atom_count (u32 LE)`, `first_atom_id (u64 LE)`
- `hot_offset (u64 LE)`, `hot_size (u64 LE)`, `cold_offset (u64 LE)`, `cold_size (u32 LE)`, `crc32 (u32 LE)`
- **Ordering Invariant**: `first_atom_id` strictly partitions `0..atom_count` monotonically; `hot_offset` strictly non-overlapping and monotonically non-decreasing; all `[offset, offset + size]` strictly `<= file_len`.

## 4. Attribute, LOD & Spatial Index Sidecars (Fixed 24 Bytes / Entry)
- `kind (u32 LE)`: `1 = ColdPreciseAttributes`, `2 = LodProxy`, `3 = SpatialOctreeIndex`, `4 = SourceMetadata`
- `crc32 (u32 LE)`, `offset (u64 LE)`, `size (u64 LE)`

## 5. Compatibility & Migration Policy
- **Same Major (`major == 1`)**: Backward-compatible additions only use reserved zero fields or append new sidecar kinds.
- **Unsupported Major (`major != 1`)**: Reader returns `MnovError::UnsupportedVersion(major)` and refuses partial parsing; migration path rebuilds `.mnov` cache cleanly from the authoritative source file referenced by `source_sha256` without losing user project metadata.
