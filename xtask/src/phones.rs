//! `phones [NAME,...]`: what the engine's GPU programs cost on phones, as Mesa's compilers for their GPUs
//! say (docs/PHONES.md). NAME: a part of a GPU's name, for that one alone.
//!
//! Mesa has a small library that plays such a GPU to its driver ("drm-shim"), so that the driver starts on a
//! machine without one, and compiles as if it were on a phone. That library is loaded into the program that
//! asks, `phones` of the edge-to-edge tests, and into nothing else. Both the drivers and it are packages of
//! Ubuntu, and this looks for them where a machine with a 64-bit ARM processor has them. GitHub's machines
//! are such (`.github/workflows/phone-compilers.yml`).

use super::{cargo, run};
use std::path::Path;
use std::process::Command;

struct Gpu {
    /// What its driver calls it, or a part of that.
    name: &'static str,
    /// What Mesa calls the driver, and the library that plays the GPU.
    driver: &'static str,
    /// Which GPU that library plays, and what else the driver wants to be told.
    variables: &'static [(&'static str, &'static str)],
}

/// Cheap phones first, then those that are faster.
const GPUS: [Gpu; 7] = [
    Gpu {
        name: "Mali-G52",
        driver: "panfrost",
        variables: &[
            ("PAN_GPU_ID", "7212"),
            // Mesa does not hold its driver to be finished for GPUs as old as this one. It gives it to those who
            // say that they know, and says then that it speaks Vulkan 1.0, which the engine does not take. What
            // the engine needs of 1.1 is all there.
            ("PAN_I_WANT_A_BROKEN_VULKAN_DRIVER", "1"),
            ("MESA_VK_VERSION_OVERRIDE", "1.1"),
        ],
    },
    Gpu { name: "Mali-G610", driver: "panfrost", variables: &[("PAN_GPU_ID", "a867")] },
    Gpu { name: "Adreno (TM) 618", driver: "freedreno", variables: &[("FD_GPU_ID", "618")] },
    Gpu { name: "Adreno (TM) 660", driver: "freedreno", variables: &[("FD_GPU_ID", "660")] },
    Gpu { name: "Adreno (TM) 730", driver: "freedreno", variables: &[("FD_GPU_ID", "730")] },
    Gpu { name: "Adreno (TM) 740", driver: "freedreno", variables: &[("FD_GPU_ID", "740")] },
    Gpu { name: "Adreno (TM) 750", driver: "freedreno", variables: &[("FD_GPU_ID", "750")] },
];

/// Where Ubuntu puts the drivers, and what plays the GPUs.
const LIBRARIES: &str = "/usr/lib/aarch64-linux-gnu";

impl Gpu {
    /// The driver, and what plays the GPU to it.
    fn libraries(&self) -> [String; 2] {
        [format!("{LIBRARIES}/libvulkan_{}.so", self.driver), format!("{LIBRARIES}/lib{}_noop_drm_shim.so", self.driver)]
    }
}

/// Those that `options` name, or all.
fn chosen(options: &[&str]) -> Result<Vec<&'static Gpu>, String> {
    let names: Vec<String> = options.iter().flat_map(|names| names.split(',')).map(str::to_lowercase).collect();
    let is_named = |gpu: &&Gpu| names.is_empty() || names.iter().any(|name| gpu.name.to_lowercase().contains(name));
    let gpus: Vec<&Gpu> = GPUS.iter().filter(is_named).collect();
    if gpus.is_empty() {
        return Err(format!("phones: there is no {}, but {}", names.join(" or "), GPUS.map(|gpu| gpu.name).join(", ")));
    }
    Ok(gpus)
}

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let gpus = chosen(options)?;
    if let Some(missing) = gpus.iter().flat_map(|gpu| gpu.libraries()).find(|library| !Path::new(library).is_file()) {
        return Err(format!(
            "phones: {missing} is not there. This takes a machine with a 64-bit ARM processor and Ubuntu's packages \
             mesa-vulkan-drivers and mesa-drm-shim."
        ));
    }
    run(cargo(root).args(["build", "-q", "-p", "e2e", "--bin", "phones"]));
    let mut incomplete = Vec::new();
    for gpu in gpus {
        println!("\n## {}\n", gpu.name);
        let [driver, plays_the_gpu] = gpu.libraries();
        let mut phones = Command::new(root.join("target/debug/phones"));
        phones.arg(gpu.name).envs(gpu.variables.iter().copied()).env("ATLAS_VK_LIB", driver).env("LD_PRELOAD", plays_the_gpu);
        // (What was compiled in a run before is asked for again.)
        phones.env("MESA_SHADER_CACHE_DISABLE", "true");
        if !phones.status().map_err(|e| format!("phones: {e}"))?.success() {
            incomplete.push(gpu.name);
        }
    }
    if incomplete.is_empty() { Ok(()) } else { Err(format!("\nphones: something is missing for {}", incomplete.join(", "))) }
}

/// Asking for costs is for the tests' tools only. So no word of it may be in the program that ships: neither the
/// extension, nor the names of its commands.
pub fn has_none_of_it(program: &Path) -> Result<String, String> {
    let bytes = std::fs::read(program).map_err(|e| format!("{}: {e}", program.display()))?;
    let has = |word: &str| bytes.windows(word.len()).any(|window| window == word.as_bytes());
    if !has("vkCreateGraphicsPipelines") {
        return Err(format!("{}: is this the program? It has no pipelines", program.display()));
    }
    match ["pipeline_executable", "PipelineExecutable"].into_iter().find(|word| has(word)) {
        Some(word) => Err(format!("{}: `{word}` is in it", program.display())),
        None => Ok("none".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_are_chosen_by_a_part_of_their_name() {
        let names = |options: &[&str]| chosen(options).map(|gpus| gpus.iter().map(|gpu| gpu.name).collect::<Vec<_>>());
        assert_eq!(names(&[]).unwrap().len(), GPUS.len());
        assert_eq!(names(&["mali"]).unwrap(), ["Mali-G52", "Mali-G610"]);
        assert_eq!(names(&["G52,730"]).unwrap(), ["Mali-G52", "Adreno (TM) 730"]);
        assert!(names(&["PowerVR"]).unwrap_err().contains("there is no powervr, but Mali-G52, "));
        // Each is another one, by its driver's name and by what plays it.
        for (i, gpu) in GPUS.iter().enumerate() {
            assert!(GPUS[..i].iter().all(|other| !other.name.contains(gpu.name) && other.variables[0] != gpu.variables[0]), "{}", gpu.name);
        }
    }

    #[test]
    fn a_program_that_could_ask_for_costs_is_found() {
        let path = std::env::temp_dir().join(format!("atlas-phones-{}", std::process::id()));
        let check = |text: &str| {
            std::fs::write(&path, text).unwrap();
            has_none_of_it(&path)
        };
        assert!(check("\0vkCreateGraphicsPipelines\0vkDestroyPipeline\0").is_ok());
        for word in
            ["VK_KHR_pipeline_executable_properties", "vkGetPipelineExecutableStatisticsKHR", "vkGetPipelineExecutablePropertiesKHR"]
        {
            let said = check(&format!("\0vkCreateGraphicsPipelines\0{word}\0"));
            assert!(said.is_err_and(|e| e.ends_with("is in it")), "{word}");
        }
        assert!(check("something else").is_err());
        let _ = std::fs::remove_file(&path);
    }
}
