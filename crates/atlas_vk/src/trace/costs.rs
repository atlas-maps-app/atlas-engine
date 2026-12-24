//! What the engine's programs cost, as the driver's own compiler says (`trace` feature, tests only).
//!
//! A driver can say of a pipeline how many instructions its programs have become, how many registers
//! they take and so on: `VK_KHR_pipeline_executable_properties`. It does if the device was made with
//! that extension and the pipeline with a flag. The engine asks for neither. While somebody
//! [asks](ask), both are added on the way to the driver, and it is asked for its numbers as soon as the
//! pipeline is there. So they are those of the pipelines that the engine makes, of the same programs and
//! in the same states. While nobody asks, every call reaches the driver as it came.
//!
//! What is added, and the questions, are what the driver is told: they are counted and written down
//! ([`journal`](super::journal)) like the engine's own calls.

use super::super::*;
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::ffi::CStr;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// The extension that all this is about.
pub const EXTENSION: &CStr = c"VK_KHR_pipeline_executable_properties";

/// A program as the driver got it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Program {
    /// `VK_SHADER_STAGE_..._BIT`.
    pub stage: u32,
    /// Its SPIR-V. (Nothing, if its module was made before anybody asked.)
    pub words: Vec<u32>,
}

/// What a compiler has made of a pipeline's programs, or of a part of one: a driver may cut a program in
/// two, or make it twice for two purposes.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    /// All the stages that are in it (`VK_SHADER_STAGE_..._BIT`).
    pub stages: u32,
    pub name: String,
    pub description: String,
    pub numbers: Vec<Number>,
}

/// One number, under the name that the driver has for it.
#[derive(Clone, PartialEq, Debug)]
pub struct Number {
    pub name: String,
    pub description: String,
    pub value: Value,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Switch(bool),
    Signed(i64),
    Whole(u64),
    Real(f64),
}

/// A call that the driver did not do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Failed {
    pub call: &'static str,
    pub result: VkResult,
}

/// What happens while somebody asks.
#[derive(Debug)]
pub enum News<'a> {
    /// There is a device, and it tells. Or why it does not.
    Device(Result<(), &'static str>),
    /// The driver is about to make a pipeline of these programs. (It may not come back: somebody has to
    /// know then which ones they were.)
    Coming(&'a [Program]),
    /// It has made it, and says this. Or it has not.
    Made(&'a [Program], Result<Vec<Part>, Failed>),
}

type Hear = Box<dyn FnMut(News<'_>) + Send>;

/// What is known of the driver's objects.
struct Known {
    /// Modules and what they were made of, as long as no other one has the same handle.
    modules: Vec<(VkShaderModule, Vec<u32>)>,
    /// The devices that tell (their handles), and how to ask them.
    devices: Vec<(usize, CostFns)>,
}

static HEAR: Mutex<Option<Hear>> = Mutex::new(None);
static KNOWN: Mutex<Known> = Mutex::new(Known { modules: Vec::new(), devices: Vec::new() });
static INSTANCE: OnceLock<InstanceFns> = OnceLock::new();
static DEVICE: OnceLock<DeviceFns> = OnceLock::new();

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Asks for the costs of every pipeline from now on, on every device that is made from now on, until the
/// returned value is dropped. `hear` gets the answers, one after the other as they come.
#[must_use]
pub fn ask(hear: impl FnMut(News<'_>) + Send + 'static) -> Asking {
    *lock(&HEAR) = Some(Box::new(hear));
    Asking(())
}

/// See [`ask`].
pub struct Asking(());

impl Drop for Asking {
    fn drop(&mut self) {
        *lock(&HEAR) = None;
        lock(&KNOWN).modules.clear();
    }
}

fn somebody_asks() -> bool {
    lock(&HEAR).is_some()
}

fn say(news: News<'_>) {
    if let Some(hear) = lock(&HEAR).as_mut() {
        hear(news);
    }
}

/// The instance's commands, with one between that lets a device tell if it can.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn instance(table: InstanceFns) -> InstanceFns {
    INSTANCE.get_or_init(|| table);
    InstanceFns { vkCreateDevice: create_device, ..table }
}

/// The device's commands, with those between that take down what is made of what, and ask.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn device(table: DeviceFns) -> DeviceFns {
    DEVICE.get_or_init(|| table);
    DeviceFns { vkCreateShaderModule: create_shader_module, vkCreateGraphicsPipelines: create_graphics_pipelines, ..table }
}

/// Text as Vulkan has it in its structures: up to the first 0.
fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `count` values from `first` on.
///
/// # Safety
/// They are there, or `count` is 0. (Vulkan allows a null pointer then, which a slice does not.)
unsafe fn list<'a, T>(first: *const T, count: u32) -> &'a [T] {
    // SAFETY: per the contract above.
    if count == 0 { &[] } else { unsafe { core::slice::from_raw_parts(first, count as usize) } }
}

/// Asks for a list as Vulkan has it: first how long it is, then for so many values. `empty` is what the
/// driver finds in their place.
fn whole_list<T: Clone>(call: &'static str, empty: T, mut ask: impl FnMut(&mut u32, *mut T) -> VkResult) -> Result<Vec<T>, Failed> {
    let mut count = 0;
    let mut result = ask(&mut count, core::ptr::null_mut());
    let mut all = vec![empty; count as usize];
    if result == VK_SUCCESS {
        result = ask(&mut count, all.as_mut_ptr());
    }
    if result != VK_SUCCESS {
        return Err(Failed { call, result });
    }
    all.truncate(count as usize);
    Ok(all)
}

/// Everything that the driver says about a pipeline.
///
/// # Safety
/// `device` was made with [`EXTENSION`] and its feature, and `pipeline` is a live one of it, made with
/// `VK_PIPELINE_CREATE_CAPTURE_STATISTICS_BIT_KHR`. `fns` are the device's.
unsafe fn costs(fns: &CostFns, device: VkDevice, pipeline: VkPipeline) -> Result<Vec<Part>, Failed> {
    let of = VkPipelineInfoKHR { pipeline, ..VkPipelineInfoKHR::new() };
    // SAFETY: per the contract above; `whole_list` hands over room for as many as it says.
    let parts = whole_list("vkGetPipelineExecutablePropertiesKHR", VkPipelineExecutablePropertiesKHR::new(), |count, out| unsafe {
        (fns.vkGetPipelineExecutablePropertiesKHR)(device, &of, count, out)
    })?;
    let numbers = |executableIndex: u32| {
        let of = VkPipelineExecutableInfoKHR { pipeline, executableIndex, ..VkPipelineExecutableInfoKHR::new() };
        // SAFETY: the same; there are more parts than `executableIndex`.
        whole_list("vkGetPipelineExecutableStatisticsKHR", VkPipelineExecutableStatisticKHR::new(), |count, out| unsafe {
            (fns.vkGetPipelineExecutableStatisticsKHR)(device, &of, count, out)
        })
    };
    let mut all = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let numbers = numbers(index as u32)?;
        all.push(Part {
            stages: part.stages,
            name: text(&part.name),
            description: text(&part.description),
            numbers: numbers.iter().map(|n| Number { name: text(&n.name), description: text(&n.description), value: value(n) }).collect(),
        });
    }
    Ok(all)
}

fn value(said: &VkPipelineExecutableStatisticKHR) -> Value {
    // SAFETY: any bits are a valid number of each of these kinds, and the driver has written the one that
    // it names. (The rest of the union is 0 from before.)
    unsafe {
        match said.format {
            VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_BOOL32_KHR => Value::Switch(said.value.b32 != VK_FALSE),
            VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_INT64_KHR => Value::Signed(said.value.i64),
            VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_FLOAT64_KHR => Value::Real(said.value.f64),
            // `..._UINT64_KHR`: there is no other.
            _ => Value::Whole(said.value.u64),
        }
    }
}

// Every function below stands for the Vulkan command it is named after. Its caller upholds that command's
// contract, so what its pointers lead to is there, and an out-pointer is valid for writes. It is written
// when the driver has returned (successfully).

unsafe extern "system" fn create_device(
    physical: VkPhysicalDevice,
    info: *const VkDeviceCreateInfo,
    alloc: *const c_void,
    out: *mut VkDevice,
) -> VkResult {
    let next = INSTANCE.get().expect("called through a table made by `instance`");
    let asked = somebody_asks();
    // SAFETY: see above. What is added lives until the driver has returned: it is an extension that the
    // driver has just said it has, with the one feature that belongs to it, before what was there.
    unsafe {
        let offered = asked
            && whole_list("vkEnumerateDeviceExtensionProperties", VkExtensionProperties::zeroed(), |count, all| {
                (next.vkEnumerateDeviceExtensionProperties)(physical, core::ptr::null(), count, all)
            })
            .is_ok_and(|all| all.iter().any(|e| text(&e.extensionName).as_bytes() == EXTENSION.to_bytes()));
        let feature = VkPhysicalDevicePipelineExecutablePropertiesFeaturesKHR {
            pNext: (*info).pNext.cast_mut(),
            pipelineExecutableInfo: VK_TRUE,
            ..VkPhysicalDevicePipelineExecutablePropertiesFeaturesKHR::new()
        };
        let mut names = list((*info).ppEnabledExtensionNames, (*info).enabledExtensionCount).to_vec();
        names.push(EXTENSION.as_ptr());
        let more = VkDeviceCreateInfo {
            pNext: (&raw const feature).cast(),
            enabledExtensionCount: names.len() as u32,
            ppEnabledExtensionNames: names.as_ptr(),
            ..*info
        };
        let result = (next.vkCreateDevice)(physical, if offered { &more } else { info }, alloc, out);
        if result != VK_SUCCESS {
            return result;
        }
        // (An older device may have had the same handle.)
        let handle = (*out).0 as usize;
        lock(&KNOWN).devices.retain(|(known, _)| *known != handle);
        if offered {
            // SAFETY: the driver's own commands, just loaded.
            let fns = CostFns::load(|name| (next.vkGetDeviceProcAddr)(*out, name)).map(|fns| fns.traced());
            if let Ok(fns) = fns {
                lock(&KNOWN).devices.push((handle, fns));
            }
            say(News::Device(fns.map(|_| ())));
        } else if asked {
            say(News::Device(Err("VK_KHR_pipeline_executable_properties")));
        }
        result
    }
}

unsafe extern "system" fn create_shader_module(
    device: VkDevice,
    info: *const VkShaderModuleCreateInfo,
    alloc: *const c_void,
    out: *mut VkShaderModule,
) -> VkResult {
    let next = DEVICE.get().expect("called through a table made by `device`").vkCreateShaderModule;
    // SAFETY: see above; the code is `codeSize` bytes in whole words.
    unsafe {
        let result = next(device, info, alloc, out);
        if result == VK_SUCCESS && somebody_asks() {
            let words = core::slice::from_raw_parts((*info).pCode, (*info).codeSize / 4).to_vec();
            let modules = &mut lock(&KNOWN).modules;
            modules.retain(|(known, _)| *known != *out);
            modules.push((*out, words));
        }
        result
    }
}

/// TRIAL ONLY, never to be landed: a program for pixels that the engine does not have.
pub struct Trial {
    /// It is made as soon as the engine makes a pipeline with this program for pixels, in the same pass and the same
    /// states.
    pub beside: Vec<u32>,
    /// The program for corners, if it is not that of the engine's pipeline.
    pub vert: Option<Vec<u32>>,
    pub words: Vec<u32>,
    /// It has a pass of its own, with three images of half floats, and is given 112 bytes with each draw and nothing else.
    pub fills: bool,
}

/// TRIAL ONLY.
pub static TRIALS: Mutex<Vec<Trial>> = Mutex::new(Vec::new());

/// TRIAL ONLY: makes the pipeline of `trial`, and says what it costs.
///
/// # Safety
/// `info` is what the driver has just made a pipeline of, for `device`; `vert` are the words of its first stage.
unsafe fn try_out(fns: Option<&CostFns>, device: VkDevice, info: &VkGraphicsPipelineCreateInfo, vert: &[u32], trial: &Trial) {
    let (i, d) = (INSTANCE.get().unwrap(), DEVICE.get().unwrap());
    // SAFETY: per the contract above. What is made here is never destroyed: the process ends soon.
    unsafe {
        let l = LayerFns::load(|name| (i.vkGetDeviceProcAddr)(device, name)).unwrap();
        let module = |words: &[u32]| {
            let info = VkShaderModuleCreateInfo { codeSize: 4 * words.len(), pCode: words.as_ptr(), ..VkShaderModuleCreateInfo::new() };
            let mut module = VkShaderModule::NULL;
            assert_eq!((d.vkCreateShaderModule)(device, &info, core::ptr::null(), &mut module), VK_SUCCESS);
            module
        };
        let mut stages = [*info.pStages, *info.pStages];
        stages[1].stage = VK_SHADER_STAGE_FRAGMENT_BIT;
        stages[1].module = module(&trial.words);
        if let Some(words) = &trial.vert {
            stages[0].module = module(words);
        }

        // Set 0 is the land's, as `atlas_gpu` makes it, set 2 the air's: a uniform buffer (6), and three images with samplers (1).
        let slot = |binding, descriptorType, stageFlags| VkDescriptorSetLayoutBinding {
            binding,
            descriptorType,
            descriptorCount: 1,
            stageFlags,
            pImmutableSamplers: core::ptr::null(),
        };
        let land = [
            slot(0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, VK_SHADER_STAGE_VERTEX_BIT),
            slot(1, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, VK_SHADER_STAGE_FRAGMENT_BIT),
            slot(2, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, VK_SHADER_STAGE_FRAGMENT_BIT),
        ];
        let air = [(0, 6), (1, 1), (2, 1), (3, 1)].map(|(binding, kind)| slot(binding, kind, VK_SHADER_STAGE_FRAGMENT_BIT));
        let sets: Vec<&[VkDescriptorSetLayoutBinding]> = if trial.fills { Vec::new() } else { vec![&land, &[], &air] };
        let sets: Vec<VkDescriptorSetLayout> = sets
            .iter()
            .map(|slots| {
                let info = VkDescriptorSetLayoutCreateInfo {
                    bindingCount: slots.len() as u32,
                    pBindings: slots.as_ptr(),
                    ..VkDescriptorSetLayoutCreateInfo::new()
                };
                let mut set = VkDescriptorSetLayout::NULL;
                assert_eq!((l.vkCreateDescriptorSetLayout)(device, &info, core::ptr::null(), &mut set), VK_SUCCESS);
                set
            })
            .collect();
        let size = if trial.fills { 112 } else { 80 };
        let range = VkPushConstantRange { stageFlags: VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, offset: 0, size };
        let of = VkPipelineLayoutCreateInfo {
            setLayoutCount: sets.len() as u32,
            pSetLayouts: sets.as_ptr(),
            pushConstantRangeCount: 1,
            pPushConstantRanges: &range,
            ..VkPipelineLayoutCreateInfo::new()
        };
        let mut layout = VkPipelineLayout::NULL;
        assert_eq!((d.vkCreatePipelineLayout)(device, &of, core::ptr::null(), &mut layout), VK_SUCCESS);

        let mut mine = VkGraphicsPipelineCreateInfo { stageCount: 2, pStages: stages.as_ptr(), layout, ..*info };
        let image = VkAttachmentDescription {
            flags: 0,
            format: VK_FORMAT_R16G16B16A16_SFLOAT,
            samples: 1,
            loadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let images = [image; 3];
        let refs = [0, 1, 2].map(|attachment| VkAttachmentReference { attachment, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL });
        let part = VkSubpassDescription { colorAttachmentCount: 3, pColorAttachments: refs.as_ptr(), ..VkSubpassDescription::zeroed() };
        let writes = VkPipelineColorBlendAttachmentState { colorWriteMask: 15, ..VkPipelineColorBlendAttachmentState::zeroed() };
        let writes = [writes; 3];
        let blend = VkPipelineColorBlendStateCreateInfo {
            attachmentCount: 3,
            pAttachments: writes.as_ptr(),
            ..VkPipelineColorBlendStateCreateInfo::new()
        };
        if trial.fills {
            let pass = VkRenderPassCreateInfo {
                attachmentCount: 3,
                pAttachments: images.as_ptr(),
                subpassCount: 1,
                pSubpasses: &part,
                ..VkRenderPassCreateInfo::new()
            };
            let mut made = VkRenderPass::NULL;
            assert_eq!((d.vkCreateRenderPass)(device, &pass, core::ptr::null(), &mut made), VK_SUCCESS);
            (mine.renderPass, mine.subpass) = (made, 0);
            mine.pColorBlendState = &blend;
            mine.pDepthStencilState = core::ptr::null();
        }
        let programs = [
            Program { stage: VK_SHADER_STAGE_VERTEX_BIT, words: trial.vert.clone().unwrap_or(vert.to_vec()) },
            Program { stage: VK_SHADER_STAGE_FRAGMENT_BIT, words: trial.words.clone() },
        ];
        say(News::Coming(&programs));
        let mut pipeline = VkPipeline::NULL;
        let result = (d.vkCreateGraphicsPipelines)(device, VkPipelineCache::NULL, 1, &mine, core::ptr::null(), &mut pipeline);
        let said = match (result, fns) {
            (VK_SUCCESS, Some(fns)) => costs(fns, device, pipeline),
            (VK_SUCCESS, None) => Ok(Vec::new()),
            _ => Err(Failed { call: "vkCreateGraphicsPipelines", result }),
        };
        say(News::Made(&programs, said));
    }
}

unsafe extern "system" fn create_graphics_pipelines(
    device: VkDevice,
    cache: VkPipelineCache,
    count: u32,
    infos: *const VkGraphicsPipelineCreateInfo,
    alloc: *const c_void,
    out: *mut VkPipeline,
) -> VkResult {
    let next = DEVICE.get().expect("called through a table made by `device`").vkCreateGraphicsPipelines;
    let fns = lock(&KNOWN).devices.iter().find(|(known, _)| *known == device.0 as usize).map(|(_, fns)| *fns);
    // SAFETY: see above. The device has the extension that the flag belongs to: it is one of those that tell.
    unsafe {
        let words = |module: VkShaderModule| {
            let known = lock(&KNOWN);
            known.modules.iter().find(|(known, _)| *known == module).map(|(_, words)| words.clone()).unwrap_or_default()
        };
        let programs = |info: &VkGraphicsPipelineCreateInfo| -> Vec<Program> {
            list(info.pStages, info.stageCount).iter().map(|s| Program { stage: s.stage, words: words(s.module) }).collect()
        };
        let trials = |fns: Option<&CostFns>, info: &VkGraphicsPipelineCreateInfo, programs: &[Program]| {
            let [vert, frag] = programs else { return };
            let (mine, others): (Vec<_>, Vec<_>) =
                core::mem::take(&mut *lock(&TRIALS)).into_iter().partition(|trial| trial.beside == frag.words);
            *lock(&TRIALS) = others;
            mine.iter().for_each(|trial| try_out(fns, device, info, &vert.words, trial));
        };
        let Some(fns) = fns.filter(|_| somebody_asks()) else {
            let result = next(device, cache, count, infos, alloc, out);
            // (A driver that does not say what programs cost: they are made all the same, to see whether they can be.)
            if std::env::var_os("ATLAS_TRIAL").is_some() {
                list(infos, count).iter().for_each(|info| trials(None, info, &programs(info)));
            }
            return result;
        };
        let with_flag = |info: &VkGraphicsPipelineCreateInfo| VkGraphicsPipelineCreateInfo {
            flags: info.flags | VK_PIPELINE_CREATE_CAPTURE_STATISTICS_BIT_KHR,
            ..*info
        };
        let infos: Vec<_> = list(infos, count).iter().map(with_flag).collect();
        let programs: Vec<_> = infos.iter().map(programs).collect();
        for programs in &programs {
            say(News::Coming(programs));
        }
        let result = next(device, cache, count, infos.as_ptr(), alloc, out);
        for (index, programs) in programs.iter().enumerate() {
            let said = match result {
                VK_SUCCESS => costs(&fns, device, *out.add(index)),
                _ => Err(Failed { call: "vkCreateGraphicsPipelines", result }),
            };
            say(News::Made(programs, said));
        }
        for (info, programs) in infos.iter().zip(&programs) {
            trials(Some(&fns), info, programs);
        }
        result
    }
}
