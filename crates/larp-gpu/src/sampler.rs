//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

enum MipBias {
    Auto,
    AutoSoft,
    Offset(f32),
    Off,
}

fn mip_bias_offset() -> f32 {
    static MODE: OnceLock<MipBias> = OnceLock::new();
    let mode = MODE.get_or_init(|| {
        let value = std::env::var("LARP_MIP_BIAS").unwrap_or_default();
        match value.trim().to_ascii_lowercase().as_str() {
            // Not set: the title's own level bias is its upscaler's already (its secondary bias, `level_bias`:
            // -1 at the full size, -1.59 at two thirds, -2 at half, as the upscaler's formula gives), so the
            // layer adds none. 4.7 to 4.7.3 added the same again and sampled every texture about a level and
            // a half finer than the console does: shimmer under the upscaler, and streaming asked for mips
            // the picture did not need (larp-amd 1153, 1164, 1190). The layer's own only where the title's
            // is left out (`LARP_SECONDARY_BIAS=0`), as before the title's was read.
            "" => {
                if secondary_bias_on() {
                    tracing::info!(
                        "samplers: the layer adds no level bias of its own, the title's is its upscaler's \
                         (LARP_MIP_BIAS=auto adds the layer's too, as 4.7 to 4.7.3 did)"
                    );
                    MipBias::Off
                } else {
                    MipBias::Auto
                }
            }
            "auto" => MipBias::Auto,
            "auto-soft" => MipBias::AutoSoft,
            "off" => MipBias::Off,
            value => match value.parse::<f32>() {
                Ok(offset) if offset.is_finite() => MipBias::Offset(offset),
                _ => {
                    tracing::warn!(value, "sampler: invalid LARP_MIP_BIAS, using auto");
                    MipBias::Auto
                }
            },
        }
    });
    let Some(ratio) = crate::dlss::render_ratio() else { return 0.0 };
    match mode {
        MipBias::Auto => ratio.log2() - 1.0,
        MipBias::AutoSoft => ratio.log2(),
        MipBias::Offset(offset) => *offset,
        MipBias::Off => 0.0,
    }
}

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self, mip_bias_offset: impl FnOnce() -> f32) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let mut bias = self.bias;
        if reduction == 0
            && self.compare < LESS
            && self.mip != 0
            && self.min_lod < self.max_lod
            && (aniso || linear(self.min) != 0 || linear(self.mag) != 0)
        {
            let offset = mip_bias_offset();
            if offset != 0.0 {
                bias = (bias + offset).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX);
            }
        }
        // A level that is no number is the lowest one (0 for the first); an
        // infinite one the largest finite; the highest no lower than the
        // lowest. Without a mip filter the console samples mip 0 only.
        let min_lod = finite_lod(self.min_lod, 0.0);
        let max_lod = if self.mip == 0 {
            min_lod
        } else {
            finite_lod(self.max_lod, min_lod).max(min_lod)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: address_mode(self.address[0]),
            AddressV: address_mode(self.address[1]),
            AddressW: address_mode(self.address[2]),
            MipLODBias: bias,
            MaxAnisotropy: if aniso {
                raised(self.anisotropy.clamp(1, 16), true, anisotropy_floor())
            } else {
                1
            },
            ComparisonFunc: comparison_func(self.compare),
            BorderColor: self.border.map(border_component),
            MinLOD: min_lod,
            MaxLOD: max_lod,
        }
    }
}

// The fields of a description the host takes as they are where they are
// valid; others become the nearest valid ones, so that no title sampler
// makes an invalid host one. From LarpCity PR 6531.

/// A host address mode (wrap 1 ... mirror once 5); any other clamps.
fn address_mode(mode: u32) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        1..=5 => D3D12_TEXTURE_ADDRESS_MODE(mode as i32),
        _ => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    }
}

/// A host comparison function (never 1 ... always 8); 0 and any other are
/// never.
fn comparison_func(func: u32) -> D3D12_COMPARISON_FUNC {
    match func {
        1..=8 => D3D12_COMPARISON_FUNC(func as i32),
        _ => D3D12_COMPARISON_FUNC_NEVER,
    }
}

/// A level the host takes: `fallback` for one that is no number, an
/// infinite one the largest finite.
fn finite_lod(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(-D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX)
    }
}

/// A border color component within [0, 1]; one that is no number is 0.
fn border_component(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(D3D12_MIN_BORDER_COLOR_COMPONENT, D3D12_MAX_BORDER_COLOR_COMPONENT)
    }
}

/// `LARP_SECONDARY_BIAS=0` (or `off`) leaves out the title's secondary bias
/// (word 12), as before; on unless so set.
fn secondary_bias_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("LARP_SECONDARY_BIAS")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        if off {
            tracing::info!("samplers: the title's secondary level bias is left out (LARP_SECONDARY_BIAS=0)");
        }
        !off
    })
}

/// Says each new pair of the title's two biases with what the host takes for
/// them (the first 16): the upscaler's is the second (`level_bias`).
fn note_bias(first: f32, second: f32, bias: f32) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
    let key = (first.to_bits(), second.to_bits());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < 16 && !seen.contains(&key) {
        seen.push(key);
        tracing::info!(first, second, host = bias, "samplers: the title's level bias (its upscaler's is the second)");
    }
}

/// The title's level bias as the host takes it: words 11 and 12 (see
/// [`level_bias`]), the second left out under `LARP_SECONDARY_BIAS=0`.
pub(crate) fn title_bias(words: &[u32; 27]) -> f32 {
    let second = if secondary_bias_on() { f32::from_bits(words[12]) } else { 0.0 };
    level_bias(f32::from_bits(words[11]), second)
}

/// The host's level bias for the console description's two, its LOD bias
/// (word 11) and its secondary LOD bias (word 12): their sum, within what
/// the host takes.
///
/// The console's sampler has both: `LOD_BIAS` (signed 5.8) and
/// `LOD_BIAS_SEC` (signed 1.4), each added to the computed level. The
/// second holds no more than -2 to 1.9375, so a larger one stops there as
/// the hardware's field does. A word that is no number is no bias.
///
/// The second is where the title puts the bias of its upscaler (-1.58 at
/// two thirds, -2 at half). Left out, every texture is sampled as the
/// render size would sample it, not the output's. From SousaTrashBin/larp
/// 6827d49.
fn level_bias(first: f32, second: f32) -> f32 {
    /// `LOD_BIAS_SEC`'s range: six bits, four of them fraction.
    const SECOND: (f32, f32) = (-2.0, 31.0 / 16.0);
    let number = |v: f32| if v.is_finite() { v } else { 0.0 };
    let sum = number(first) + number(second).clamp(SECOND.0, SECOND.1);
    sum.clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: {
            let bias = title_bias(words);
            note_bias(f(11), f(12), bias);
            bias
        },
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host(mip_bias_offset)
}

#[cfg(test)]
mod tests {
    use super::Fields;

    #[test]
    fn bias_only_changes_mipmapped_texture_filters() {
        let linear = Fields {
            mag: 1,
            min: 1,
            mip: 2,
            mode: 0,
            address: [1; 3],
            anisotropy: 8,
            compare: 1,
            min_lod: 0.0,
            max_lod: 8.0,
            bias: 0.5,
            border: [0.0; 4],
        };
        let offset = || -1.5;
        assert_eq!(linear.host(offset).MipLODBias, -1.0);
        assert_eq!(Fields { min: 3, ..linear }.host(offset).MipLODBias, -1.0);
        for excluded in [
            Fields { compare: 2, ..linear },
            Fields { mode: 1, ..linear },
            Fields { mode: 2, ..linear },
            Fields { mip: 0, ..linear },
            Fields { max_lod: 0.0, ..linear },
            Fields { mag: 0, min: 0, ..linear },
        ] {
            assert_eq!(excluded.host(offset).MipLODBias, linear.bias);
        }
    }

    /// A console description with these two bias words and nothing else.
    fn described(first: f32, second: f32) -> [u32; 27] {
        let mut words = [0u32; 27];
        words[11] = first.to_bits();
        words[12] = second.to_bits();
        words
    }

    #[test]
    fn the_secondary_bias_reaches_the_host_sampler() {
        use super::title_bias;
        // As the title writes its upscaler's bias: the second word alone.
        assert_eq!(title_bias(&described(0.0, -2.0)), -2.0);
        assert_eq!(title_bias(&described(0.0, -1.585)), -1.585);
        // A description with none has none.
        assert_eq!(title_bias(&described(0.0, 0.0)), 0.0);
        // The first alone, as before, and the two together.
        assert_eq!(title_bias(&described(0.5, 0.0)), 0.5);
        assert_eq!(title_bias(&described(0.5, -1.5)), -1.0);
    }

    #[test]
    fn a_bias_stays_within_what_the_hardware_and_the_host_take() {
        use super::level_bias;
        // The second stops at its field's ends.
        assert_eq!(level_bias(0.0, -2.585), -2.0);
        assert_eq!(level_bias(0.0, 3.0), 1.9375);
        // The sum stops at the host's.
        assert_eq!(level_bias(-15.0, -2.0), -16.0);
        assert_eq!(level_bias(15.0, 1.0), 15.99);
        // A word that is no number is none.
        assert_eq!(level_bias(f32::NAN, -2.0), -2.0);
        assert_eq!(level_bias(0.5, f32::INFINITY), 0.5);
    }
}

#[cfg(test)]
mod description_tests {
    use super::{Fields, anisotropy_floor, raised};
    use windows::Win32::Graphics::Direct3D12::*;

    /// A bilinear sampler with linear mips that wraps.
    fn plain() -> Fields {
        Fields {
            mag: 1,
            min: 1,
            mip: 2,
            mode: 0,
            address: [1; 3],
            anisotropy: 8,
            compare: 1,
            min_lod: 0.0,
            max_lod: 8.0,
            bias: 0.5,
            border: [0.0; 4],
        }
    }

    /// Fields a title may rightly give reach the host as they are: address
    /// modes 1 to 5, comparisons 0 (as never) to 8, finite levels in order,
    /// border colors in [0, 1], levels of anisotropy 1 to 16.
    #[test]
    fn valid_fields_reach_the_host_as_they_are() {
        let none = || 0.0;
        for address in 1..=5u32 {
            for compare in 0..=8u32 {
                for (min_lod, max_lod) in [(0.0, 0.0), (0.0, 8.0), (-2.5, 13.0), (1.0, f32::MAX), (-f32::MAX, f32::MAX)] {
                    for border in [[0.0; 4], [1.0; 4], [0.25, 0.5, 0.75, 1.0], [-0.0, 0.0, 1.0, 0.0]] {
                        for mip in 0..=2 {
                            let other = address % 5 + 1;
                            let f = Fields { address: [address, other, 3], compare, min_lod, max_lod, border, mip, ..plain() };
                            let d = f.host(none);
                            let at = format!("{f:?}");
                            assert_eq!([d.AddressU.0, d.AddressV.0, d.AddressW.0], [address as i32, other as i32, 3], "{at}");
                            assert_eq!(d.ComparisonFunc.0, compare.max(1) as i32, "{at}");
                            assert_eq!(d.BorderColor.map(f32::to_bits), border.map(f32::to_bits), "{at}");
                            assert_eq!(d.MinLOD, min_lod, "{at}");
                            assert_eq!(d.MaxLOD, if mip == 0 { min_lod } else { max_lod }, "{at}");
                            assert_eq!(d.MipLODBias, 0.5, "{at}");
                        }
                    }
                }
            }
        }
        for anisotropy in 1..=16 {
            let d = Fields { mag: 3, min: 3, anisotropy, ..plain() }.host(none);
            assert_eq!(d.MaxAnisotropy, raised(anisotropy, true, anisotropy_floor()));
            assert_eq!(d.Filter.0, 0x55);
            assert_eq!(Fields { anisotropy, ..plain() }.host(none).MaxAnisotropy, 1);
        }
    }

    /// Fields no host sampler takes become ones it does: other address
    /// modes clamp, other comparisons are never, a level that is no number
    /// is the lowest one (0 for the first), infinite levels the largest
    /// finite ones, the highest level no lower than the lowest, border
    /// colors within [0, 1] (no number: 0), anisotropy within 1 to 16.
    #[test]
    fn invalid_fields_become_ones_the_host_takes() {
        let none = || 0.0;
        let d = Fields { address: [0, 6, u32::MAX], ..plain() }.host(none);
        assert_eq!([d.AddressU, d.AddressV, d.AddressW], [D3D12_TEXTURE_ADDRESS_MODE_CLAMP; 3]);
        for compare in [9, 10, 99, u32::MAX] {
            let d = Fields { compare, ..plain() }.host(none);
            assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER, "{compare}");
            assert_eq!(d.Filter.0 >> 7, 0, "{compare}: no comparison sampler");
        }
        let max = D3D12_FLOAT32_MAX;
        for (mip, min_lod, max_lod, want) in [
            (2, f32::NAN, 8.0, (0.0, 8.0)),
            (2, f32::INFINITY, 8.0, (max, max)),
            (2, 4.0, 1.0, (4.0, 4.0)),
            (2, f32::NAN, f32::INFINITY, (0.0, max)),
            (2, 2.5, f32::NAN, (2.5, 2.5)),
            (2, f32::NEG_INFINITY, f32::NEG_INFINITY, (-max, -max)),
            (1, 3.0, f32::NAN, (3.0, 3.0)),
            (0, f32::NAN, 8.0, (0.0, 0.0)),
            (0, f32::INFINITY, 8.0, (max, max)),
        ] {
            let d = Fields { mip, min_lod, max_lod, ..plain() }.host(none);
            assert_eq!((d.MinLOD, d.MaxLOD), want, "mip {mip}, levels {min_lod} to {max_lod}");
        }
        let d = Fields { border: [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 2.5], ..plain() }.host(none);
        assert_eq!(d.BorderColor, [0.0, 0.0, 1.0, 1.0]);
        let d = Fields { border: [-0.25, 0.0, 0.5, 1.0], ..plain() }.host(none);
        assert_eq!(d.BorderColor, [0.0, 0.0, 0.5, 1.0]);
        for (anisotropy, want) in [(0, 1), (17, 16), (u32::MAX, 16)] {
            assert_eq!(Fields { mag: 3, min: 3, anisotropy, ..plain() }.host(none).MaxAnisotropy, want, "{anisotropy}");
        }
    }

    /// Samplers of fields no host sampler takes, made with the debug layer
    /// on: it says nothing of any, and the device stays.
    ///
    /// In a process of its own (this test binary again, this test alone):
    /// D3D12 has one device per adapter in a process, and turning the debug
    /// layer on after a device was made removes that device. An earlier test
    /// of the same run that made the layer's device (`crate::host::host()`,
    /// kept for the process, e.g. `descriptor::host::tests::
    /// a_sampler_heap_keeps_its_plain_samplers_past_the_titles_slots`) left
    /// `D3D12CreateDevice` here that device, removed (`0x887A0007`), and
    /// this test would remove the device the later tests use.
    #[test]
    #[ignore = "requires D3D12 with the debug layer (Graphics Tools)"]
    fn the_host_takes_samplers_of_invalid_fields() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::core::Interface;
        const ALONE: &str = "LARP_TEST_DEBUG_LAYER_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = concat!(module_path!(), "::the_host_takes_samplers_of_invalid_fields");
            let name = name.split_once("::").map_or(name, |(_, path)| path);
            let out = std::process::Command::new(std::env::current_exe().expect("the test binary"))
                .args([name, "--exact", "--include-ignored", "--nocapture", "--test-threads=1"])
                .env(ALONE, "1")
                .output()
                .expect("the test's own process");
            let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "in a process of its own: {said}");
            return;
        }
        let none = || 0.0;
        let nan = f32::NAN;
        let inf = f32::INFINITY;
        let invalid = [
            Fields { address: [0, 6, u32::MAX], ..plain() },
            Fields { compare: 9, ..plain() },
            Fields { compare: u32::MAX, mode: 1, ..plain() },
            Fields { min_lod: nan, max_lod: nan, ..plain() },
            Fields { min_lod: inf, max_lod: 1.0, ..plain() },
            Fields { min_lod: 4.0, max_lod: 1.0, ..plain() },
            Fields { min_lod: -inf, max_lod: inf, ..plain() },
            Fields { mip: 0, min_lod: nan, ..plain() },
            Fields { address: [4; 3], border: [nan, -inf, inf, 2.5], ..plain() },
            Fields { mag: 3, min: 3, anisotropy: 0, ..plain() },
            Fields { mag: 3, min: 3, anisotropy: u32::MAX, ..plain() },
        ];
        // SAFETY: plain D3D12 calls on objects made here; slot 0 of the heap.
        unsafe {
            let mut debug: Option<ID3D12Debug> = None;
            D3D12GetDebugInterface(&mut debug).expect("the debug layer");
            debug.expect("the debug layer").EnableDebugLayer();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device");
            let device = device.expect("a device");
            let queue: ID3D12InfoQueue = device.cast().expect("the debug layer's messages");
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .expect("a sampler heap");
            let at = heap.GetCPUDescriptorHandleForHeapStart();
            queue.ClearStoredMessages();
            for fields in invalid {
                device.CreateSampler(&fields.host(none), at);
                let n = queue.GetNumStoredMessages();
                let mut said = Vec::new();
                for i in 0..n {
                    let mut size = 0;
                    if queue.GetMessage(i, None, &mut size).is_err() || size == 0 {
                        continue;
                    }
                    let mut buffer = vec![0u64; size.div_ceil(8)];
                    let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                    if queue.GetMessage(i, Some(message), &mut size).is_ok() {
                        let m = &*message;
                        let text = std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength);
                        said.push(String::from_utf8_lossy(text).trim_end_matches('\0').to_owned());
                    }
                }
                queue.ClearStoredMessages();
                assert!(n == 0 && device.GetDeviceRemovedReason().is_ok(), "{fields:?}: {said:?}");
            }
        }
    }
}

/// `LARP_ANISOTROPY=<2..16>`: samplers the title made anisotropic filter at
/// this level at least (the console build asks for 2x to 8x): sharper ground
/// and road textures at flat angles; other samplers stay as they are. Unset,
/// `0` or `off`: the title's levels, on every card. From SousaTrashBin/larp a46b0a1 (larp-winner b615502).
pub(crate) fn anisotropy_floor() -> Option<u32> {
    static FLOOR: OnceLock<Option<u32>> = OnceLock::new();
    *FLOOR.get_or_init(|| {
        let text = std::env::var("LARP_ANISOTROPY").ok();
        let floor = match text.as_deref() {
            // (Unasked, the title's own level on every card: the console's picture. The source of
            // this, vodka-rdna abd7f390, raises it to 16 on AMD.)
            None => None,
            text => parse_floor(text),
        };
        if let Some(n) = floor {
            tracing::info!("samplers: anisotropic ones filter at {n}x at least (LARP_ANISOTROPY)");
        }
        floor
    })
}

fn parse_floor(text: Option<&str>) -> Option<u32> {
    let n: u32 = text?.trim().trim_end_matches(['x', 'X']).parse().ok()?;
    (2..=16).contains(&n).then_some(n)
}

/// The level a sampler filters at on the host: the title's `level`, raised
/// to `floor` when the sampler is anisotropic (its filter says so and its
/// level is over 1).
pub(crate) fn raised(level: u32, anisotropic: bool, floor: Option<u32>) -> u32 {
    match floor {
        Some(n) if anisotropic && level > 1 => level.max(n).min(16),
        _ => level,
    }
}

#[cfg(test)]
mod anisotropy_tests {
    use super::{parse_floor, raised};

    #[test]
    fn the_switch_reads_a_level_from_2_to_16() {
        assert_eq!(parse_floor(None), None);
        assert_eq!(parse_floor(Some("16")), Some(16));
        assert_eq!(parse_floor(Some(" 8x ")), Some(8));
        for bad in ["", "0", "1", "17", "on", "off", "-4"] {
            assert_eq!(parse_floor(Some(bad)), None, "{bad}");
        }
    }

    #[test]
    fn only_anisotropic_samplers_are_raised_and_never_lowered() {
        assert_eq!(raised(4, true, None), 4);
        assert_eq!(raised(4, true, Some(16)), 16);
        assert_eq!(raised(2, true, Some(8)), 8);
        assert_eq!(raised(16, true, Some(8)), 16);
        assert_eq!(raised(1, true, Some(16)), 1);
        assert_eq!(raised(4, false, Some(16)), 4);
    }
}
