// The entries of the fog tile-list bounds check in `by_hash::CODE` (CS_GenerateRayCoords,
// 0x750..0x75c): data only, read by the code there (which says what an entry means) and by
// tests/fog_tile_bounds.rs; not part of the translator's identity (`crate::SOURCES`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
// The active lanes hold an unpacked tile coordinate in v0 (x), v5 (y).
&[
    0x7DA8_000C, // 750 v_cmpx_gt_u32 s12, v0 (x < width)
    0x7DA8_0A0D, // 754 v_cmpx_gt_u32 s13, v5 (y < height)
    0xBF88_0016, // 758 s_cbranch_execz 0x7b4 (exit before the atomic and the store)
]
