//! ONNX Runtime, loaded at run time from its pinned library (ADR-0022): one
//! environment per process, shared by NER and OCR.
//!
//! Where the models run (ADR-0094): on the CPU unless the process asked for
//! the GPU with [`select_device`]. On Windows and Linux (x86_64) that is
//! CUDA, with the GPU build of ONNX Runtime (`veilq models fetch gpu`) and the
//! CUDA libraries of the system; on macOS (Apple silicon) CoreML, which the
//! pinned runtime already has. A GPU that was asked for and cannot be used is
//! an error, never a silent run on the CPU.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::SessionBuilder;

use crate::Error;

/// Where the models of this process run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Device {
    Cpu,
    /// CUDA, with the GPU build of ONNX Runtime at this path.
    Cuda(PathBuf),
    /// CoreML (macOS), with the pinned runtime.
    CoreMl,
}

impl Device {
    /// How it is named in messages and in `veilq models list`.
    pub fn name(&self) -> &'static str {
        match self {
            Device::Cpu => "cpu",
            Device::Cuda(_) => "gpu (CUDA)",
            Device::CoreMl => "gpu (CoreML)",
        }
    }
}

static DEVICE: OnceLock<Device> = OnceLock::new();

/// What a caller asks for: `cpu` (the default) or `gpu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Cpu,
    Gpu,
}

impl std::str::FromStr for Choice {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "cpu" => Ok(Choice::Cpu),
            "gpu" => Ok(Choice::Gpu),
            other => Err(Error::Format(format!(
                "device `{other}`: neither `cpu` nor `gpu`"
            ))),
        }
    }
}

/// Resolves `choice` on this platform with the models in `model_dir`; an
/// error when the GPU cannot be offered here (no build for the platform,
/// its runtime not fetched).
pub fn resolve(choice: Choice, model_dir: &Path) -> Result<Device, Error> {
    match choice {
        Choice::Cpu => Ok(Device::Cpu),
        Choice::Gpu if cfg!(all(target_os = "macos", target_arch = "aarch64")) => {
            Ok(Device::CoreMl)
        }
        Choice::Gpu => match crate::models::gpu_runtime(model_dir) {
            Some(lib) => Ok(Device::Cuda(lib)),
            None if crate::models::pinned_for(crate::models::GPU).is_empty() => Err(Error::Format(
                "--device gpu: this release has no GPU build for this platform \
                     (CUDA on Windows and Linux x86_64, CoreML on macOS with Apple silicon)"
                    .into(),
            )),
            None => Err(Error::ModelMissing {
                detector: crate::models::GPU.into(),
                hint: "run `veilq models fetch gpu`",
            }),
        },
    }
}

/// Sets where the models of this process run; before the first model is
/// loaded, once. A second call with another device is an error.
pub fn select_device(device: Device) -> Result<(), Error> {
    let set = DEVICE.get_or_init(|| device.clone());
    if *set != device {
        return Err(Error::Format(format!(
            "the device is already {}, not {}",
            set.name(),
            device.name()
        )));
    }
    Ok(())
}

/// Where the models of this process run.
pub fn device() -> &'static Device {
    DEVICE.get_or_init(|| Device::Cpu)
}

/// The process's environment; the first call loads the library at `runtime`
/// (on CUDA: the GPU build instead).
pub fn env(runtime: &Path) -> Result<&'static Environment, Error> {
    static ENV: OnceLock<Environment> = OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let runtime = match device() {
        Device::Cuda(lib) => lib.as_path(),
        _ => runtime,
    };
    let env = ort::init_from(runtime)
        .map_err(|e| Error::Format(format!("ONNX Runtime {}: {e}", runtime.display())))?
        .with_name("veilq")
        .build()
        .map_err(|e| Error::Format(format!("ONNX Runtime: {e}")))?;
    Ok(ENV.get_or_init(|| env))
}

/// A session builder on the process's device. On the GPU the execution
/// provider must register, or the model does not load (fail closed): a
/// missing CUDA or cuDNN is an error that names it.
pub fn builder(env: &Environment) -> Result<SessionBuilder, Error> {
    let b = Session::builder(env).map_err(|e| Error::Format(format!("ONNX Runtime: {e}")))?;
    let (ep, hint) = match device() {
        Device::Cpu => return Ok(b),
        Device::Cuda(_) => (
            ort::ep::CUDA::default().build(),
            "CUDA 13 and cuDNN 9 must be installed and on the library path",
        ),
        Device::CoreMl => (
            ort::ep::CoreML::default().build(),
            "CoreML (macOS 14 or later)",
        ),
    };
    b.with_execution_providers([ep.error_on_failure()])
        .map_err(|e| Error::Format(format!("--device gpu: {e} ({hint})")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_cpu_or_gpu() {
        assert_eq!("cpu".parse::<Choice>().unwrap(), Choice::Cpu);
        assert_eq!("gpu".parse::<Choice>().unwrap(), Choice::Gpu);
        assert!("cuda".parse::<Choice>().is_err());
    }

    #[test]
    fn the_gpu_without_its_runtime_is_an_error() {
        // Fail closed: asked for the GPU, never a quiet run on the CPU.
        let dir = tempfile::tempdir().unwrap();
        let got = resolve(Choice::Gpu, dir.path());
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(got.unwrap(), Device::CoreMl);
        } else {
            assert!(got.is_err());
        }
        assert_eq!(resolve(Choice::Cpu, dir.path()).unwrap(), Device::Cpu);
    }
}
