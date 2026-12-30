use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const AUTOMATIC_MEMORY_MB: u32 = 0;
pub const MANUAL_MEMORY_MIN_MB: u32 = 1024;
pub const MANUAL_MEMORY_MAX_MB: u32 = 32768;

const MIN_HEAP_MB: u32 = 512;
const MAX_AUTO_HEAP_MB: u32 = 16384;
const THIRTY_TWO_BIT_MAX_HEAP_MB: u32 = 1024;
const MEMORY_ROUNDING_MB: u64 = 256;
const FIRST_BUDGET_BAND_MB: u64 = 8192;
const SYSTEM_RESERVE_PERCENT: u64 = 15;
const MIN_SYSTEM_RESERVE_MB: u64 = 1024;
const MAX_SYSTEM_RESERVE_MB: u64 = 4096;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemorySnapshot {
    pub total_mb: u64,
    pub available_mb: u64,
}

impl MemorySnapshot {
    pub fn sample() -> Result<Self, String> {
        detected_memory_budget()
            .ok_or_else(|| "无法读取当前可用物理内存，不能安全计算自动内存分配".to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaInfo {
    pub major_version: u32,
    pub is_64_bit: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GcPreset {
    #[default]
    Auto,
    StandardG1,
    TunedG1,
    Zgc,
    GenerationalZgc,
    None,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MemorySource {
    Automatic,
    InstanceOverride,
    NativeJvmArgs,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkloadLevel {
    Vanilla,
    Light,
    Medium,
    Heavy,
    VeryHeavy,
}

impl WorkloadLevel {
    pub fn recommended_min_mb(self) -> u32 {
        match self {
            Self::Vanilla => 0,
            Self::Light => 2048,
            Self::Medium => 3072,
            Self::Heavy => 4096,
            Self::VeryHeavy => 5120,
        }
    }

    pub fn recommended_max_mb(self) -> u32 {
        match self {
            Self::Vanilla => 0,
            Self::Light => 3072,
            Self::Medium => 4096,
            Self::Heavy => 6144,
            Self::VeryHeavy => 8192,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeJvmPolicy {
    pub heap_cap_mb: Option<u32>,
    pub initial_heap_mb: Option<u32>,
    pub heap_arguments_present: bool,
    pub has_duplicate_upper_heap_controls: bool,
    pub has_argument_file_reference: bool,
    pub gc_arguments: Vec<String>,
    pub gc_selector_count: usize,
}

impl NativeJvmPolicy {
    pub fn has_gc_policy(&self) -> bool {
        !self.gc_arguments.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryResolution {
    pub heap_mib: u32,
    pub source: MemorySource,
    pub gc_args: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub snapshot: MemorySnapshot,
    pub mod_count: usize,
    pub workload: WorkloadLevel,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPreviewInput {
    pub memory_mb: u32,
    pub minecraft_version: String,
    pub mod_loader: String,
    pub mod_loader_version: String,
    pub java_path: String,
}

pub fn resolve_memory(
    requested_mb: u32,
    snapshot: MemorySnapshot,
    mod_count: usize,
    java: JavaInfo,
    native: &NativeJvmPolicy,
    gc_preset: GcPreset,
) -> MemoryResolution {
    let workload = workload_for_mod_count(mod_count);
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    if native.has_argument_file_reference {
        errors.push(
            "Minecraft 原生 JVM 参数包含 @argfile，无法安全确认其中的堆与 GC 参数所有权，已拒绝启动"
                .to_string(),
        );
    }
    if native.heap_cap_mb == Some(0) {
        errors.push("Minecraft 原生 JVM 最大堆参数为 0，无法形成有效的内存预算".to_string());
    }
    let (source, mut heap_mib) = if requested_mb != AUTOMATIC_MEMORY_MB {
        if u64::from(requested_mb) > snapshot.available_mb {
            errors.push(format!(
                "手动内存 {requested_mb} MB 超过当前可用物理内存 {} MB，已拒绝启动；请关闭其他程序或降低手动值",
                snapshot.available_mb
            ));
        }
        if requested_mb < MANUAL_MEMORY_MIN_MB {
            errors.push(format!(
                "手动内存 {requested_mb} MB 低于允许的 {MANUAL_MEMORY_MIN_MB} MB 下限"
            ));
        }
        if requested_mb > MANUAL_MEMORY_MAX_MB {
            errors.push(format!(
                "手动内存 {requested_mb} MB 超过允许的 {MANUAL_MEMORY_MAX_MB} MB 上限"
            ));
        }
        if let Some(native_cap) = native.heap_cap_mb {
            warnings.push(format!(
                "已使用实例手动内存覆盖 Minecraft 原生 JVM 上限（{native_cap} MB）"
            ));
        }
        (MemorySource::InstanceOverride, requested_mb)
    } else {
        match automatic_base_budget_mb(snapshot.available_mb) {
            Ok(base_budget) => {
                let safe_budget = base_budget.min(MAX_AUTO_HEAP_MB);
                if let Some(native_cap) = native.heap_cap_mb {
                    if native_cap > 0
                        && native_cap <= safe_budget
                        && !native.has_duplicate_upper_heap_controls
                        && (java.is_64_bit || native_cap <= THIRTY_TWO_BIT_MAX_HEAP_MB)
                    {
                        warnings.push(format!(
                            "已保留 Minecraft 原生 JVM 堆上限（{native_cap} MB）"
                        ));
                        (MemorySource::NativeJvmArgs, native_cap)
                    } else {
                        if native.has_duplicate_upper_heap_controls {
                            warnings.push(format!(
                                "Minecraft 原生 JVM 参数包含多个最大堆设置，LUMEN 将保留其他原生参数并合并为一个安全上限 {safe_budget} MB"
                            ));
                        } else {
                            warnings.push(format!(
                                "Minecraft 原生 JVM 堆上限（{native_cap} MB）超过当前安全预算 {safe_budget} MB，LUMEN 将保留其他原生参数并施加保护上限"
                            ));
                        }
                        (MemorySource::Automatic, safe_budget)
                    }
                } else {
                    (MemorySource::Automatic, safe_budget)
                }
            }
            Err(error) => {
                errors.push(error);
                (MemorySource::Automatic, 0)
            }
        }
    };

    if !java.is_64_bit && heap_mib > THIRTY_TWO_BIT_MAX_HEAP_MB {
        heap_mib = THIRTY_TWO_BIT_MAX_HEAP_MB;
        warnings.push(
            "检测到 32 位 Java，最大堆已限制为 1024 MB；建议改用 64 位 Java Runtime".to_string(),
        );
    }

    if let Some(initial_heap) = native.initial_heap_mb {
        if initial_heap > 0 && heap_mib > 0 && initial_heap > heap_mib {
            errors.push(format!(
                "Minecraft 原生 JVM 初始堆 {initial_heap} MB 超过最终最大堆 {heap_mib} MB；为避免 JVM 参数冲突已拒绝启动"
            ));
        }
    }

    if heap_mib > 0 && heap_mib < MIN_HEAP_MB {
        errors.push(format!(
            "当前仅能安全提供 {heap_mib} MB Java 堆，低于 {MIN_HEAP_MB} MB；请关闭其他程序释放内存"
        ));
    }

    let workload_min = workload.recommended_min_mb();
    let workload_max = workload.recommended_max_mb();
    if heap_mib > 0 && workload_min > heap_mib {
        warnings.push(format!(
            "当前可用内存预计只支持 {heap_mib} MB Java 堆，低于 {mod_count} 个 Mod 的建议范围 {workload_min}–{workload_max} MB；可关闭其他程序释放内存，但自动分配不会突破安全预算"
        ));
    }

    let (gc_args, mut gc_warnings, mut gc_errors) = resolve_gc_arguments(gc_preset, java, native);
    warnings.append(&mut gc_warnings);
    errors.append(&mut gc_errors);

    MemoryResolution {
        heap_mib,
        source,
        gc_args,
        warnings,
        errors,
        snapshot,
        mod_count,
        workload,
    }
}

fn automatic_base_budget_mb(available_mb: u64) -> Result<u32, String> {
    let reserve = (available_mb.saturating_mul(SYSTEM_RESERVE_PERCENT) / 100)
        .clamp(MIN_SYSTEM_RESERVE_MB, MAX_SYSTEM_RESERVE_MB);
    let usable = available_mb.saturating_sub(reserve);
    if usable < u64::from(MIN_HEAP_MB) {
        return Err(format!(
            "当前可用物理内存 {available_mb} MB，扣除系统预留 {reserve} MB 后不足以提供 {MIN_HEAP_MB} MB Java 堆；请关闭其他程序后重试"
        ));
    }

    let first_band = usable.min(FIRST_BUDGET_BAND_MB);
    let excess_band = usable.saturating_sub(FIRST_BUDGET_BAND_MB);
    let raw = first_band.saturating_mul(80) / 100 + excess_band.saturating_mul(20) / 100;
    let rounded = raw / MEMORY_ROUNDING_MB * MEMORY_ROUNDING_MB;
    if rounded < u64::from(MIN_HEAP_MB) {
        return Err(format!(
            "当前可用物理内存 {available_mb} MB，扣除系统预留后只能安全提供不足 {MIN_HEAP_MB} MB Java 堆；请关闭其他程序后重试"
        ));
    }

    Ok(rounded.min(u64::from(MAX_AUTO_HEAP_MB)) as u32)
}

fn workload_for_mod_count(mod_count: usize) -> WorkloadLevel {
    match mod_count {
        0 => WorkloadLevel::Vanilla,
        1..=30 => WorkloadLevel::Light,
        31..=80 => WorkloadLevel::Medium,
        81..=150 => WorkloadLevel::Heavy,
        _ => WorkloadLevel::VeryHeavy,
    }
}

fn resolve_gc_arguments(
    preset: GcPreset,
    java: JavaInfo,
    native: &NativeJvmPolicy,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut errors = Vec::new();

    if preset == GcPreset::Auto && native.gc_selector_count > 1 {
        errors
            .push("Minecraft 原生 JVM 参数包含多个互相冲突的 GC 选择开关，已拒绝启动".to_string());
        return (Vec::new(), warnings, errors);
    }

    if preset == GcPreset::Auto && native.gc_selector_count == 1 {
        return (native.gc_arguments.clone(), warnings, errors);
    }
    if preset == GcPreset::Auto && native.has_gc_policy() {
        let mut arguments = standard_g1();
        arguments.extend(native.gc_arguments.iter().cloned());
        return (arguments, warnings, errors);
    }

    let effective = match preset {
        GcPreset::Auto => GcPreset::StandardG1,
        other => other,
    };
    if preset != GcPreset::None && !java.is_64_bit {
        warnings.push("32 位 Java 已回退到标准 G1GC".to_string());
        return (standard_g1(), warnings, errors);
    }

    match effective {
        GcPreset::Auto | GcPreset::StandardG1 => (standard_g1(), warnings, errors),
        GcPreset::TunedG1 => (
            vec![
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UseG1GC",
                "-XX:G1NewSizePercent=20",
                "-XX:G1ReservePercent=20",
                "-XX:MaxGCPauseMillis=50",
                "-XX:G1HeapRegionSize=32M",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            warnings,
            errors,
        ),
        GcPreset::Zgc => {
            if java.major_version >= 15 {
                (vec!["-XX:+UseZGC".to_string()], warnings, errors)
            } else {
                warnings.push(format!(
                    "Java {} 不支持生产可用的 ZGC，已回退到标准 G1GC",
                    java.major_version
                ));
                (standard_g1(), warnings, errors)
            }
        }
        GcPreset::GenerationalZgc => {
            if java.major_version >= 23 {
                (vec!["-XX:+UseZGC".to_string()], warnings, errors)
            } else if java.major_version >= 21 {
                (
                    vec!["-XX:+UseZGC".to_string(), "-XX:+ZGenerational".to_string()],
                    warnings,
                    errors,
                )
            } else if java.major_version >= 15 {
                warnings.push(format!(
                    "Java {} 不支持分代 ZGC，已回退到普通 ZGC",
                    java.major_version
                ));
                (vec!["-XX:+UseZGC".to_string()], warnings, errors)
            } else {
                warnings.push(format!(
                    "Java {} 不支持 ZGC，已回退到标准 G1GC",
                    java.major_version
                ));
                (standard_g1(), warnings, errors)
            }
        }
        GcPreset::None => (Vec::new(), warnings, errors),
    }
}

fn standard_g1() -> Vec<String> {
    vec!["-XX:+UseG1GC".to_string()]
}

pub fn analyze_native_jvm_args(args: &[String], snapshot: MemorySnapshot) -> NativeJvmPolicy {
    let mut heap_caps = Vec::new();
    let mut initial_heaps = Vec::new();
    let mut max_ram_mb = None;
    let mut percentage_caps = Vec::new();
    let mut initial_percentage = None;
    let mut gc_arguments = Vec::new();
    let mut gc_selector_count = 0;
    let mut heap_arguments_present = false;
    let mut upper_heap_categories = HashSet::new();
    let mut has_duplicate_upper_heap_controls = false;
    let mut has_argument_file_reference = false;

    for argument in args {
        if argument.starts_with('@') {
            has_argument_file_reference = true;
        }
        if is_heap_argument(argument) {
            heap_arguments_present = true;
        }
        if let Some(category) = upper_heap_control_category(argument) {
            if !upper_heap_categories.insert(category) {
                has_duplicate_upper_heap_controls = true;
            }
        }
        if is_gc_selector(argument) {
            gc_selector_count += 1;
        }
        if is_gc_argument(argument) {
            gc_arguments.push(argument.clone());
        }
        if let Some(value) = argument.strip_prefix("-Xmx") {
            if let Some(mb) = parse_memory_megabytes(value) {
                heap_caps.push(mb);
            }
        } else if let Some(value) = argument.strip_prefix("-XX:MaxRAM=") {
            if let Some(mb) = parse_memory_megabytes(value) {
                max_ram_mb = Some(mb);
            }
        } else if let Some(value) = argument
            .strip_prefix("-XX:MaxRAMPercentage=")
            .or_else(|| argument.strip_prefix("-XX:InitialRAMPercentage="))
            .or_else(|| argument.strip_prefix("-XX:ErgoHeapSizeLimit="))
        {
            if argument.starts_with("-XX:MaxRAMPercentage=") {
                if let Some(percentage) = parse_percentage(value) {
                    percentage_caps.push(percentage);
                }
            } else if argument.starts_with("-XX:InitialRAMPercentage=") {
                if let Some(percentage) = parse_percentage(value) {
                    initial_percentage = Some(percentage);
                }
            } else if let Some(mb) = parse_memory_megabytes(value) {
                if mb > 0 {
                    heap_caps.push(mb);
                }
            }
        } else if let Some(value) = argument.strip_prefix("-XX:MaxHeapSize=") {
            if let Some(mb) = parse_memory_megabytes(value) {
                heap_caps.push(mb);
            }
        } else if let Some(value) = argument
            .strip_prefix("-XX:InitialHeapSize=")
            .or_else(|| argument.strip_prefix("-XX:NewSize="))
            .or_else(|| argument.strip_prefix("-XX:MaxNewSize="))
        {
            if let Some(mb) = parse_memory_megabytes(value) {
                if argument.starts_with("-XX:InitialHeapSize=") && mb > 0 {
                    initial_heaps.push(mb);
                }
            }
        } else if let Some(value) = argument.strip_prefix("-Xms") {
            if let Some(mb) = parse_memory_megabytes(value) {
                if mb > 0 {
                    initial_heaps.push(mb);
                }
            }
        }
    }

    let percentage_base = max_ram_mb.unwrap_or(snapshot.total_mb);
    if let Some(percentage) = initial_percentage {
        let mb = scaled_megabytes(percentage_base, percentage);
        if mb > 0 {
            initial_heaps.push(mb);
        }
    }
    for percentage in percentage_caps {
        let mb = scaled_megabytes(percentage_base, percentage);
        if mb > 0 {
            heap_caps.push(mb);
        }
    }

    NativeJvmPolicy {
        heap_cap_mb: heap_caps
            .into_iter()
            .min()
            .and_then(|value| u32::try_from(value).ok()),
        initial_heap_mb: initial_heaps
            .into_iter()
            .max()
            .map(|value| value.min(u64::from(u32::MAX)) as u32),
        heap_arguments_present,
        has_duplicate_upper_heap_controls,
        has_argument_file_reference,
        gc_arguments,
        gc_selector_count,
    }
}

pub fn is_heap_argument(argument: &str) -> bool {
    argument.starts_with("-Xmx")
        || argument.starts_with("-Xms")
        || argument.starts_with("-Xmn")
        || option_name(argument).is_some_and(|name| {
            matches!(
                name,
                "MaxHeapSize"
                    | "InitialHeapSize"
                    | "MaxNewSize"
                    | "NewSize"
                    | "MaxRAMPercentage"
                    | "InitialRAMPercentage"
                    | "MinRAMPercentage"
                    | "ErgoHeapSizeLimit"
                    | "SoftMaxHeapSize"
                    | "MaxRAM"
            )
        })
}

pub fn is_upper_heap_argument(argument: &str) -> bool {
    is_explicit_heap_cap_argument(argument)
        || option_name(argument).is_some_and(|name| {
            matches!(
                name,
                "MaxRAMPercentage" | "ErgoHeapSizeLimit" | "SoftMaxHeapSize" | "MaxRAM"
            )
        })
}

fn is_explicit_heap_cap_argument(argument: &str) -> bool {
    argument.starts_with("-Xmx") || option_name(argument).is_some_and(|name| name == "MaxHeapSize")
}

fn upper_heap_control_category(argument: &str) -> Option<&'static str> {
    if is_explicit_heap_cap_argument(argument) {
        return Some("explicit-max-heap");
    }
    option_name(argument).and_then(|name| match name {
        "MaxRAMPercentage" => Some("max-ram-percentage"),
        "ErgoHeapSizeLimit" => Some("ergo-heap-size-limit"),
        "SoftMaxHeapSize" => Some("soft-max-heap-size"),
        "MaxRAM" => Some("max-ram"),
        _ => None,
    })
}

pub fn is_gc_argument(argument: &str) -> bool {
    is_gc_selector(argument)
        || option_base_name(argument).is_some_and(|name| {
            matches!(
                name,
                "ZGenerational"
                    | "UnlockExperimentalVMOptions"
                    | "ConcGCThreads"
                    | "ParallelGCThreads"
                    | "MaxGCPauseMillis"
                    | "GCTimeRatio"
                    | "InitiatingHeapOccupancyPercent"
                    | "UseStringDeduplication"
                    | "ExplicitGCInvokesConcurrent"
                    | "DisableExplicitGC"
            ) || name.starts_with("G1")
                || name.starts_with("Z")
                || name.starts_with("ParallelGC")
        })
}

fn is_gc_selector(argument: &str) -> bool {
    option_base_name(argument).is_some_and(|name| {
        matches!(
            name,
            "UseG1GC"
                | "UseZGC"
                | "UseShenandoahGC"
                | "UseSerialGC"
                | "UseParallelGC"
                | "UseConcMarkSweepGC"
                | "UseEpsilonGC"
        )
    })
}

fn option_name(argument: &str) -> Option<&str> {
    argument
        .strip_prefix("-XX:")
        .map(|value| value.split('=').next().unwrap_or(value))
}

fn option_base_name(argument: &str) -> Option<&str> {
    option_name(argument).map(|name| name.trim_start_matches(['+', '-']))
}

fn parse_memory_megabytes(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (digits, multiplier) = match trimmed.as_bytes().last().copied() {
        Some(b'K' | b'k') => (&trimmed[..trimmed.len() - 1], 1024_u64),
        Some(b'M' | b'm') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(2)),
        Some(b'G' | b'g') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(3)),
        Some(b'T' | b't') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(4)),
        _ => (trimmed, 1_u64),
    };
    let amount = digits.parse::<u64>().ok()?;
    let bytes = amount.checked_mul(multiplier)?;
    Some(bytes / (1024 * 1024))
}

fn parse_percentage(value: &str) -> Option<f64> {
    let percentage = value.trim().parse::<f64>().ok()?;
    (percentage.is_finite() && (0.0..=1000.0).contains(&percentage)).then_some(percentage)
}

fn scaled_megabytes(base_mb: u64, percentage: f64) -> u64 {
    let scaled = ((base_mb as f64 * percentage) / 100.0).floor();
    if scaled.is_finite() && scaled >= 0.0 {
        scaled.min(u64::MAX as f64) as u64
    } else {
        0
    }
}

pub fn count_active_mods(mod_loader: &str, game_directory: &Path) -> usize {
    if mod_loader.eq_ignore_ascii_case("vanilla") {
        return 0;
    }
    let mods_directory = game_directory.join("mods");
    let Ok(entries) = fs::read_dir(mods_directory) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.ends_with(".jar") && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .count()
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    structure_size: u32,
    memory_load: u32,
    total_physical: u64,
    available_physical: u64,
    total_page_file: u64,
    available_page_file: u64,
    total_virtual: u64,
    available_virtual: u64,
    available_extended_virtual: u64,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
}

#[cfg(windows)]
fn detected_memory_budget() -> Option<MemorySnapshot> {
    let mut status = MemoryStatusEx {
        structure_size: std::mem::size_of::<MemoryStatusEx>() as u32,
        ..MemoryStatusEx::default()
    };
    let succeeded = unsafe { GlobalMemoryStatusEx(&mut status) };
    if succeeded == 0 || status.total_physical == 0 {
        return None;
    }
    Some(MemorySnapshot {
        total_mb: status.total_physical / (1024 * 1024),
        available_mb: status.available_physical / (1024 * 1024),
    })
}

#[cfg(not(windows))]
fn detected_memory_budget() -> Option<MemorySnapshot> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(available_mb: u64) -> MemorySnapshot {
        MemorySnapshot {
            total_mb: 32768,
            available_mb,
        }
    }

    fn java(major_version: u32, is_64_bit: bool) -> JavaInfo {
        JavaInfo {
            major_version,
            is_64_bit,
        }
    }

    #[test]
    fn segmented_budget_uses_available_memory_and_dynamic_reserve() {
        let eight_gb = resolve_memory(
            0,
            snapshot(8192),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(eight_gb.heap_mib, 5376);

        let sixteen_gb = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(sixteen_gb.heap_mib, 7680);

        let huge = resolve_memory(
            0,
            snapshot(65536),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(huge.heap_mib, MAX_AUTO_HEAP_MB);
    }

    #[test]
    fn low_available_memory_errors_instead_of_forcing_a_minimum() {
        let resolution = resolve_memory(
            0,
            snapshot(1500),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(resolution.heap_mib, 0);
        assert!(resolution
            .errors
            .iter()
            .any(|error| error.contains("关闭其他程序")));
    }

    #[test]
    fn mod_count_only_produces_a_recommendation_warning() {
        let base = resolve_memory(
            0,
            snapshot(4096),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        let packed = resolve_memory(
            0,
            snapshot(4096),
            151,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(packed.heap_mib, base.heap_mib);
        assert_eq!(packed.workload, WorkloadLevel::VeryHeavy);
        assert!(packed
            .warnings
            .iter()
            .any(|warning| warning.contains("建议范围")));
        assert!(packed.errors.is_empty());
    }

    #[test]
    fn thirty_two_bit_java_is_capped_and_manual_values_are_pressure_checked() {
        let capped = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(17, false),
            &Default::default(),
            GcPreset::Auto,
        );
        assert_eq!(capped.heap_mib, THIRTY_TWO_BIT_MAX_HEAP_MB);
        assert!(capped
            .warnings
            .iter()
            .any(|warning| warning.contains("32 位 Java")));

        let overcommitted = resolve_memory(
            8192,
            snapshot(4096),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert!(overcommitted
            .errors
            .iter()
            .any(|error| error.contains("超过当前可用物理内存")));

        let outside_instance_range = resolve_memory(
            512,
            snapshot(16384),
            0,
            java(21, true),
            &Default::default(),
            GcPreset::Auto,
        );
        assert!(outside_instance_range
            .errors
            .iter()
            .any(|error| error.contains("1024 MB 下限")));
    }

    #[test]
    fn native_heap_policy_is_parsed_as_a_safety_cap() {
        let args = vec![
            "-Xmx4G".to_string(),
            "-XX:MaxRAMPercentage=25".to_string(),
            "-XX:ErgoHeapSizeLimit=3G".to_string(),
        ];
        let policy = analyze_native_jvm_args(&args, snapshot(16384));
        assert_eq!(policy.heap_cap_mb, Some(3072));
        assert!(policy.heap_arguments_present);

        let single_upper_bound = NativeJvmPolicy {
            heap_cap_mb: Some(3072),
            ..NativeJvmPolicy::default()
        };
        let resolution = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &single_upper_bound,
            GcPreset::Auto,
        );
        assert_eq!(resolution.heap_mib, 3072);
        assert_eq!(resolution.source, MemorySource::NativeJvmArgs);
    }

    #[test]
    fn max_ram_percentage_uses_total_or_explicit_max_ram_instead_of_available_memory() {
        let constrained_machine = MemorySnapshot {
            total_mb: 8192,
            available_mb: 4096,
        };
        let total_based = analyze_native_jvm_args(
            &["-XX:MaxRAMPercentage=25".to_string()],
            constrained_machine,
        );
        assert_eq!(
            total_based.heap_cap_mb,
            Some(2048),
            "-XX:MaxRAMPercentage must use JVM-visible total memory, not transient available memory"
        );

        let explicit_max_ram = analyze_native_jvm_args(
            &[
                "-XX:MaxRAM=6G".to_string(),
                "-XX:MaxRAMPercentage=50".to_string(),
            ],
            constrained_machine,
        );
        assert_eq!(explicit_max_ram.heap_cap_mb, Some(3072));

        let initial_before_max_ram = analyze_native_jvm_args(
            &[
                "-XX:InitialRAMPercentage=25".to_string(),
                "-XX:MaxRAM=6G".to_string(),
                "-XX:MaxRAMPercentage=50".to_string(),
            ],
            constrained_machine,
        );
        assert_eq!(initial_before_max_ram.initial_heap_mb, Some(1536));
        assert_eq!(initial_before_max_ram.heap_cap_mb, Some(3072));
    }

    #[test]
    fn native_initial_heap_is_tracked_and_conflicting_initial_heap_is_rejected() {
        let policy = analyze_native_jvm_args(
            &[
                "-Xms2G".to_string(),
                "-XX:InitialHeapSize=1536M".to_string(),
            ],
            snapshot(4096),
        );
        assert_eq!(policy.initial_heap_mb, Some(2048));

        let resolution = resolve_memory(
            1024,
            snapshot(16384),
            0,
            java(21, true),
            &policy,
            GcPreset::Auto,
        );
        assert!(resolution
            .errors
            .iter()
            .any(|error| error.contains("初始堆")));
    }

    #[test]
    fn native_heap_above_the_safe_budget_is_not_trusted_blindly() {
        let policy = analyze_native_jvm_args(&["-Xmx8G".to_string()], snapshot(4096));
        let resolution = resolve_memory(
            0,
            snapshot(4096),
            0,
            java(21, true),
            &policy,
            GcPreset::Auto,
        );
        assert_eq!(resolution.source, MemorySource::Automatic);
        assert_eq!(resolution.heap_mib, 2304);
        assert!(resolution
            .warnings
            .iter()
            .any(|warning| warning.contains("施加保护上限")));
    }

    #[test]
    fn duplicate_or_indirect_heap_controls_cannot_silently_win_by_option_order() {
        let duplicate_policy = analyze_native_jvm_args(
            &["-Xmx4G".to_string(), "-Xmx8G".to_string()],
            snapshot(16384),
        );
        assert!(duplicate_policy.has_duplicate_upper_heap_controls);
        let duplicate = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &duplicate_policy,
            GcPreset::Auto,
        );
        assert_eq!(duplicate.source, MemorySource::Automatic);
        assert_eq!(duplicate.heap_mib, 7680);

        let duplicate_percentage = analyze_native_jvm_args(
            &[
                "-XX:MaxRAMPercentage=25".to_string(),
                "-XX:MaxRAMPercentage=50".to_string(),
            ],
            snapshot(16384),
        );
        assert!(duplicate_percentage.has_duplicate_upper_heap_controls);

        let soft_only =
            analyze_native_jvm_args(&["-XX:SoftMaxHeapSize=4G".to_string()], snapshot(16384));
        assert_eq!(soft_only.heap_cap_mb, None);

        let argfile = analyze_native_jvm_args(&["@jvm.args".to_string()], snapshot(16384));
        let indirect = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &argfile,
            GcPreset::Auto,
        );
        assert!(indirect
            .errors
            .iter()
            .any(|error| error.contains("@argfile")));
    }

    #[test]
    fn modern_minecraft_combined_ergonomic_heap_policy_is_preserved() {
        let policy = analyze_native_jvm_args(
            &[
                "-XX:ErgoHeapSizeLimit=4G".to_string(),
                "-XX:MaxRAMPercentage=25".to_string(),
            ],
            MemorySnapshot {
                total_mb: 32768,
                available_mb: 16384,
            },
        );
        assert_eq!(policy.heap_cap_mb, Some(4096));
        assert!(!policy.has_duplicate_upper_heap_controls);

        let resolution = resolve_memory(
            0,
            MemorySnapshot {
                total_mb: 32768,
                available_mb: 16384,
            },
            0,
            java(25, true),
            &policy,
            GcPreset::Auto,
        );
        assert_eq!(resolution.source, MemorySource::NativeJvmArgs);
        assert_eq!(resolution.heap_mib, 4096);
        assert!(resolution.errors.is_empty());
    }

    #[test]
    fn native_gc_policy_is_preserved_without_launcher_duplication() {
        let args = vec![
            "-XX:+UseZGC".to_string(),
            "-XX:ZCollectionInterval=5".to_string(),
        ];
        let policy = analyze_native_jvm_args(&args, snapshot(16384));
        let resolution = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &policy,
            GcPreset::Auto,
        );
        assert_eq!(resolution.gc_args, args);

        let tuning_only = analyze_native_jvm_args(
            &[
                "-XX:MaxGCPauseMillis=80".to_string(),
                "-XX:+DisableExplicitGC".to_string(),
            ],
            snapshot(16384),
        );
        let resolution = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &tuning_only,
            GcPreset::Auto,
        );
        assert_eq!(resolution.gc_args[0], "-XX:+UseG1GC");
        assert!(resolution
            .gc_args
            .contains(&"-XX:MaxGCPauseMillis=80".to_string()));
        assert!(resolution
            .gc_args
            .contains(&"-XX:+DisableExplicitGC".to_string()));
    }

    #[test]
    fn default_gc_is_standard_g1_and_optional_gc_presets_follow_java_version() {
        let native = NativeJvmPolicy::default();
        assert_eq!(
            resolve_gc_arguments(GcPreset::Auto, java(21, true), &native).0,
            vec!["-XX:+UseG1GC"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::Zgc, java(17, true), &native).0,
            vec!["-XX:+UseZGC"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::GenerationalZgc, java(21, true), &native).0,
            vec!["-XX:+UseZGC", "-XX:+ZGenerational"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::GenerationalZgc, java(22, true), &native).0,
            vec!["-XX:+UseZGC", "-XX:+ZGenerational"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::GenerationalZgc, java(23, true), &native).0,
            vec!["-XX:+UseZGC"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::GenerationalZgc, java(24, true), &native).0,
            vec!["-XX:+UseZGC"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::Zgc, java(14, true), &native).0,
            vec!["-XX:+UseG1GC"]
        );
        assert_eq!(
            resolve_gc_arguments(GcPreset::Zgc, java(21, false), &native).0,
            vec!["-XX:+UseG1GC"]
        );
    }

    #[test]
    fn native_conflicting_gc_selectors_are_rejected() {
        let args = vec!["-XX:+UseG1GC".to_string(), "-XX:+UseZGC".to_string()];
        let policy = analyze_native_jvm_args(&args, snapshot(16384));
        let resolution = resolve_memory(
            0,
            snapshot(16384),
            0,
            java(21, true),
            &policy,
            GcPreset::Auto,
        );
        assert!(resolution
            .errors
            .iter()
            .any(|error| error.contains("互相冲突的 GC")));
        assert!(is_gc_argument("-XX:+DisableExplicitGC"));
        assert!(is_gc_argument("-XX:+UnlockExperimentalVMOptions"));
    }

    #[test]
    fn parses_memory_sizes_and_percentages() {
        assert_eq!(parse_memory_megabytes("4g"), Some(4096));
        assert_eq!(parse_memory_megabytes("512M"), Some(512));
        assert_eq!(parse_memory_megabytes("4294967296"), Some(4096));
        assert_eq!(parse_percentage("25"), Some(25.0));
        assert_eq!(parse_percentage("25.5"), Some(25.5));
        assert_eq!(parse_percentage("not-a-number"), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_memory_probe_reports_a_plausible_budget() {
        let snapshot = MemorySnapshot::sample().expect("Windows memory query should succeed");
        assert!(snapshot.total_mb > 0);
        assert!(snapshot.available_mb <= snapshot.total_mb);
    }
}
