//! Detectors and the models they need (ADR-0005, ADR-0022).
//!
//! A model is fetched only by `veilq models fetch` (or installed from a
//! directory with `veilq models install --from`), from a URL with a SHA-256
//! compiled into the binary; what does not match is discarded. A run never
//! downloads. A detector the policy requires whose files are not installed
//! ends the run with exit code 2.
//!
//! ONNX Runtime and PDFium are code that veilq loads: they are pinned like a
//! model, as an archive of each platform (a release archive, or ONNX
//! Runtime's Python wheel) and the library in it.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::Error;

/// The detectors a policy can name.
pub const DETECTORS: &[&str] = &["pattern", "ner", "ocr", "face", "signature", "verifier"];

/// What `veilq models` fetches: the detectors with a model, `htr` (a second
/// reading of lines OCR read badly, as handwriting; #59), and `pdf` (PDFium,
/// which renders a PDF's pages for OCR; ADR-0023).
pub const COMPONENTS: &[&str] = &[
    "ner",
    "ocr",
    "htr",
    "face",
    "face-verify",
    "signature",
    "pdf",
];

/// The detectors that run in ONNX Runtime.
const ON_RUNTIME: &[&str] = &["ner", "ocr", "htr", "face", "face-verify", "signature"];

/// A file a detector needs, as compiled into the binary.
#[derive(Debug)]
pub struct PinnedFile {
    pub detector: &'static str,
    /// Where it is installed, relative to the model directory.
    pub file: &'static str,
    /// Where it is downloaded from: `base/name`.
    pub base: &'static str,
    pub name: &'static str,
    /// SHA-256 of what the URL serves.
    pub sha256: &'static str,
    /// For an archive (`.zip`, `.tgz`): the member that becomes `file`.
    pub member: Option<&'static str>,
    /// Only for this OS and architecture (`std::env::consts`); `None`: all.
    pub target: Option<(&'static str, &'static str)>,
}

impl PinnedFile {
    pub fn url(&self) -> String {
        format!("{}/{}", self.base, self.name)
    }
}

/// ONNX Runtime 1.31.1 (MIT) as Microsoft publishes it on PyPI: one wheel
/// per platform, of which only the library is installed; nothing of Python
/// is needed or run (ADR-0079, #174: its GitHub release answers 404 since
/// 2026-11-27). The library is the same in every Python version's wheel.
const ORT_WIN_X64: &str = "https://files.pythonhosted.org/packages/45/b2/793b4051d8dc6acb379ead9b72050f0ffa283ca49a6904add2e218b83e2e";
const ORT_LINUX_X64: &str = "https://files.pythonhosted.org/packages/eb/27/c6a823bac55b2977bea2027c3ec9393a2c1002cb9a09eb40354563e02730";
const ORT_LINUX_ARM64: &str = "https://files.pythonhosted.org/packages/ba/e4/1ed1a7a5f4702d899091fa2b976d377995250c307326ec8dc9ae6378aa13";
const ORT_MACOS_ARM64: &str = "https://files.pythonhosted.org/packages/0e/f7/cecc0efeeea83bff2f7789ae1b80f27fa0f0210d6d9d66d1f0031a6b5e47";
/// The CUDA build of the same ONNX Runtime (`onnxruntime-gpu` 1.31.1, MIT),
/// for `--device gpu` on Windows and Linux x86_64 (ADR-0094). Of each wheel
/// the runtime and its two CUDA providers are installed, side by side; CUDA
/// and cuDNN themselves come from the system, never from veilq.
const ORT_GPU_WIN_X64: &str = "https://files.pythonhosted.org/packages/05/ec/fe99397c6d6582fe26502b608f132a1c7748381fa72523c8b7a0686b9b14";
const ORT_GPU_LINUX_X64: &str = "https://files.pythonhosted.org/packages/22/97/9531b4d9e566cf2a0f04b4b5c26a3bc0ef2e2e0b6bc943a02c0eead98cf7";
const ORT_GPU_WIN_WHEEL: &str = "onnxruntime_gpu-1.31.1-cp312-cp312-win_amd64.whl";
const ORT_GPU_WIN_SHA: &str = "2bb1e9373baba88f6415257f5b6a589d23e23c16004f7d89adf4344eada5749e";
const ORT_GPU_LINUX_WHEEL: &str = "onnxruntime_gpu-1.31.1-cp312-cp312-manylinux_2_28_x86_64.whl";
const ORT_GPU_LINUX_SHA: &str = "05d548956197b9d01f59b625de740e0d6be3593f874e241a12dc0362650ecdf7";

/// The component `veilq models fetch gpu` installs: not a detector, the CUDA
/// build of ONNX Runtime that `--device gpu` loads.
pub const GPU: &str = "gpu";
/// The ONNX export of `urchade/gliner_multi_pii-v1` (Apache-2.0) that
/// onnx-community publishes on Hugging Face, at a fixed revision (ADR-0022):
/// veilq ships and hosts no model.
const NER_REPO: &str = "https://huggingface.co/onnx-community/gliner_multi_pii-v1/resolve/2e0397a7e8a250d76c37122232b3cbde42c8d629";
const NER_ONNX: &str = "https://huggingface.co/onnx-community/gliner_multi_pii-v1/resolve/2e0397a7e8a250d76c37122232b3cbde42c8d629/onnx";

/// PaddleOCR's detector (PP-OCRv3) and Latin recogniser (PP-OCRv5) in
/// ONNX (Apache-2.0), as `monkt/paddleocr-onnx` publishes them on Hugging
/// Face, at a fixed revision (ADR-0023).
const OCR_DET: &str = "https://huggingface.co/monkt/paddleocr-onnx/resolve/7b02d0a30a07ba2b92ad1ff5a8941ae2c633de65/detection/v3";
const OCR_LATIN: &str = "https://huggingface.co/monkt/paddleocr-onnx/resolve/7b02d0a30a07ba2b92ad1ff5a8941ae2c633de65/languages/latin";

/// `naeyn/de-htr-web-v2` (Apache-2.0; trained on the ScaDS.AI German
/// handwriting lines, CC BY 4.0, and `fhswf/german_handwriting`, AFL-3.0, as
/// its `NOTICE-training-data.md` says): a CTC recogniser of modern German
/// handwriting, int8, at a fixed revision (#59).
const HTR: &str =
    "https://huggingface.co/naeyn/de-htr-web-v2/resolve/6241c1ff0fd42725e0dc46fcd3217469cac851bb";

/// YuNet 2023mar (MIT), the face detector of the OpenCV Zoo, as `opencv`
/// publishes it on Hugging Face, at a fixed revision (ADR-0038).
const FACE: &str = "https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f1014a5ee5d74a42acee58bafc9d0a310";

/// veilq-face-verify-v1: MobileNetV3-small (`timm/mobilenetv3_small_100`,
/// Apache-2.0) fine-tuned by nuetzliches on synthetic pictures only to tell a
/// weak face box from an icon, a hand or a photo's detail; Apache-2.0,
/// published on Hugging Face, at a fixed revision (ADR-0065).
const FACE_VERIFY: &str = "https://huggingface.co/nuetzliches/veilq-face-verify-v1/resolve/68675ec05cb534744ae7e66afd619fc77bb9c0d1";

/// veilq-signature-v5: YOLOS-tiny (`mdefrance/yolos-tiny-signature-detection`,
/// Apache-2.0) fine-tuned by nuetzliches on synthetic letters, web pages,
/// hand-filled forms and public-domain photos, and on tiles of wide pictures,
/// to find handwritten signatures, also on a photo or a small photo card, and
/// leave photos, watermarks, stamps, logos, printed headings and the values a
/// hand writes into a form; Apache-2.0, published on Hugging Face, at a fixed
/// revision (ADR-0048, ADR-0068).
const SIGNATURE: &str = "https://huggingface.co/nuetzliches/veilq-signature-v5/resolve/9066ca7fabb7baeab47ec7c125b65cc4e9130d1e";

/// PDFium (BSD-3-Clause, with the licences of its parts in the archive), as
/// `bblanchon/pdfium-binaries` (MIT) builds it, at the version whose API
/// pdfium-render binds (ADR-0023).
const PDFIUM: &str = "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8125";

/// The files of this release.
pub const PINNED: &[PinnedFile] = &[
    PinnedFile {
        detector: "ocr",
        file: "ocr/pp-ocrv3-det/det.onnx",
        base: OCR_DET,
        name: "det.onnx",
        sha256: "ee40e80071ba3a320d4efda75f3e22047a7d049e9bf7bcaaf9daea23fc21b935",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "ocr",
        file: "ocr/latin-pp-ocrv5-rec/rec.onnx",
        base: OCR_LATIN,
        name: "rec.onnx",
        sha256: "614ffc2d6d3902d360fad7f1b0dd455ee45e877069d14c4e51a99dc4ef144409",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "ocr",
        file: "ocr/latin-pp-ocrv5-rec/dict.txt",
        base: OCR_LATIN,
        name: "dict.txt",
        sha256: "3c0a8a79b612653c25f765271714f71281e4e955962c153e272b7b8c1d2b13ff",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "htr",
        file: "htr/de-htr-web-v2/model.onnx",
        base: HTR,
        name: "model.onnx",
        sha256: "b576a0a1281b9be46b2574028b75575e041b7d7cb650f063886e733467cc1499",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "htr",
        file: "htr/de-htr-web-v2/config.json",
        base: HTR,
        name: "config.json",
        sha256: "4ebd69d9d27b398ea3997b031318accc13123f6a8950def1fedc6e364cb758fa",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "face",
        file: "face/yunet-2023mar/model.onnx",
        base: FACE,
        name: "face_detection_yunet_2023mar.onnx",
        sha256: "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "face-verify",
        file: "face-verify/veilq-face-verify-v1/model.onnx",
        base: FACE_VERIFY,
        name: "model.onnx",
        sha256: "cfaeca8700aa35e7c2693b8515b264f14248e42627ed5959ae5ffd9a6b837e75",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "signature",
        file: "signature/veilq-signature-v5/model.onnx",
        base: SIGNATURE,
        name: "model.onnx",
        sha256: "bce063456cd61c4645eac224096f183e8d10026b76f805f1f87bcd88c80bbda0",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "ner",
        file: "ner/gliner_multi_pii-v1-fp16/model.onnx",
        base: NER_ONNX,
        name: "model_fp16.onnx",
        sha256: "e756837e13d16ef832f6cd9fca473c2c3dd1eb232cab13e6443d958d608e797b",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "ner",
        file: "ner/gliner_multi_pii-v1-fp16/tokenizer.json",
        base: NER_REPO,
        name: "tokenizer.json",
        sha256: "914bd3c8fb7b525af9e23b60d0ec7b1248ddb2b99014efd9c02ebeb022f8cab7",
        member: None,
        target: None,
    },
    PinnedFile {
        detector: "runtime",
        file: "onnxruntime-1.31.1/onnxruntime.dll",
        base: ORT_WIN_X64,
        name: "onnxruntime-1.31.1-cp312-cp312-win_amd64.whl",
        sha256: "ae8a9a351efda685cc59a66226cdefaa37a126c1d66872ca23a2de9425326130",
        member: Some("onnxruntime/capi/onnxruntime.dll"),
        target: Some(("windows", "x86_64")),
    },
    PinnedFile {
        detector: "runtime",
        file: "onnxruntime-1.31.1/libonnxruntime.so",
        base: ORT_LINUX_X64,
        name: "onnxruntime-1.31.1-cp312-cp312-manylinux_2_28_x86_64.whl",
        sha256: "1f3dea47f2f0e5117c2404cea7d21fd253ae7836a3bf167a501cdfbb2600d536",
        member: Some("onnxruntime/capi/libonnxruntime.so.1.31.1"),
        target: Some(("linux", "x86_64")),
    },
    PinnedFile {
        detector: "runtime",
        file: "onnxruntime-1.31.1/libonnxruntime.so",
        base: ORT_LINUX_ARM64,
        name: "onnxruntime-1.31.1-cp312-cp312-manylinux_2_28_aarch64.whl",
        sha256: "0b9a492176886992e0e875f06bc0367e333f5fff11711a2d642e18b02f3009cc",
        member: Some("onnxruntime/capi/libonnxruntime.so.1.31.1"),
        target: Some(("linux", "aarch64")),
    },
    PinnedFile {
        detector: "runtime",
        file: "onnxruntime-1.31.1/libonnxruntime.dylib",
        base: ORT_MACOS_ARM64,
        name: "onnxruntime-1.31.1-cp312-cp312-macosx_14_0_arm64.whl",
        sha256: "96dd2564b10ea7153ad9c207e7cd8e5917cb3ba521e0e0a62ac03486fdc8d56c",
        member: Some("onnxruntime/capi/libonnxruntime.1.31.1.dylib"),
        target: Some(("macos", "aarch64")),
    },
    // The runtime first: `gpu_runtime` names the first file of the component.
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/onnxruntime.dll",
        base: ORT_GPU_WIN_X64,
        name: ORT_GPU_WIN_WHEEL,
        sha256: ORT_GPU_WIN_SHA,
        member: Some("onnxruntime/capi/onnxruntime.dll"),
        target: Some(("windows", "x86_64")),
    },
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/onnxruntime_providers_shared.dll",
        base: ORT_GPU_WIN_X64,
        name: ORT_GPU_WIN_WHEEL,
        sha256: ORT_GPU_WIN_SHA,
        member: Some("onnxruntime/capi/onnxruntime_providers_shared.dll"),
        target: Some(("windows", "x86_64")),
    },
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/onnxruntime_providers_cuda.dll",
        base: ORT_GPU_WIN_X64,
        name: ORT_GPU_WIN_WHEEL,
        sha256: ORT_GPU_WIN_SHA,
        member: Some("onnxruntime/capi/onnxruntime_providers_cuda.dll"),
        target: Some(("windows", "x86_64")),
    },
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/libonnxruntime.so",
        base: ORT_GPU_LINUX_X64,
        name: ORT_GPU_LINUX_WHEEL,
        sha256: ORT_GPU_LINUX_SHA,
        member: Some("onnxruntime/capi/libonnxruntime.so.1.31.1"),
        target: Some(("linux", "x86_64")),
    },
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/libonnxruntime_providers_shared.so",
        base: ORT_GPU_LINUX_X64,
        name: ORT_GPU_LINUX_WHEEL,
        sha256: ORT_GPU_LINUX_SHA,
        member: Some("onnxruntime/capi/libonnxruntime_providers_shared.so"),
        target: Some(("linux", "x86_64")),
    },
    PinnedFile {
        detector: GPU,
        file: "onnxruntime-gpu-1.31.1/libonnxruntime_providers_cuda.so",
        base: ORT_GPU_LINUX_X64,
        name: ORT_GPU_LINUX_WHEEL,
        sha256: ORT_GPU_LINUX_SHA,
        member: Some("onnxruntime/capi/libonnxruntime_providers_cuda.so"),
        target: Some(("linux", "x86_64")),
    },
    PinnedFile {
        detector: "pdf",
        file: "pdfium-8125/pdfium.dll",
        base: PDFIUM,
        name: "pdfium-win-x64.tgz",
        sha256: "9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b",
        member: Some("bin/pdfium.dll"),
        target: Some(("windows", "x86_64")),
    },
    PinnedFile {
        detector: "pdf",
        file: "pdfium-8125/libpdfium.so",
        base: PDFIUM,
        name: "pdfium-linux-x64.tgz",
        sha256: "e1c3ce6e270cb5e0c20816b379ad9f2c1309972697c505f508de92bf5e7d6659",
        member: Some("lib/libpdfium.so"),
        target: Some(("linux", "x86_64")),
    },
    PinnedFile {
        detector: "pdf",
        file: "pdfium-8125/libpdfium.so",
        base: PDFIUM,
        name: "pdfium-linux-arm64.tgz",
        sha256: "8b8818f2ec57d1b213d952ca6d7f0ffeca9d0110487d0e20ad83ba918bc92efa",
        member: Some("lib/libpdfium.so"),
        target: Some(("linux", "aarch64")),
    },
    PinnedFile {
        detector: "pdf",
        file: "pdfium-8125/libpdfium.dylib",
        base: PDFIUM,
        name: "pdfium-mac-arm64.tgz",
        sha256: "4939bd935ac83ddc09a3a4f038bc43a19cea1660316a3667f26cb07a070e139d",
        member: Some("lib/libpdfium.dylib"),
        target: Some(("macos", "aarch64")),
    },
];

/// What `detector` needs on this platform: its files and, for a model,
/// ONNX Runtime.
pub fn pinned_for(detector: &str) -> Vec<&'static PinnedFile> {
    PINNED
        .iter()
        .filter(|f| {
            f.detector == detector || (f.detector == "runtime" && ON_RUNTIME.contains(&detector))
        })
        .filter(|f| {
            f.target.is_none_or(|(os, arch)| {
                os == std::env::consts::OS && arch == std::env::consts::ARCH
            })
        })
        .collect()
}

/// Whether every file of `detector` is in `model_dir` (and there are any).
pub fn installed(detector: &str, model_dir: &Path) -> bool {
    let files = pinned_for(detector);
    !files.is_empty() && files.iter().all(|f| model_dir.join(f.file).is_file())
}

/// Whether `detector` runs without a model (built into the binary, or an
/// endpoint the policy configures).
fn needs_no_model(detector: &str) -> bool {
    matches!(detector, "pattern" | "verifier")
}

/// Fails unless every detector in `required` can run with the models in
/// `model_dir`.
pub fn check_required(required: &[String], model_dir: &Path) -> Result<(), Error> {
    for detector in required {
        if needs_no_model(detector) {
            continue;
        }
        if !installed(detector, model_dir) {
            return Err(Error::ModelMissing {
                detector: detector.clone(),
                hint: if pinned_for(detector).is_empty() {
                    "this release pins no model for it on this platform"
                } else {
                    "run `veilq models fetch`"
                },
            });
        }
    }
    Ok(())
}

/// The installed files of OCR: detector, recogniser, dictionary, runtime.
pub fn ocr_files(model_dir: &Path) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    if !installed("ocr", model_dir) {
        return None;
    }
    let files = pinned_for("ocr");
    let find = |suffix: &str| {
        files
            .iter()
            .find(|f| f.file.ends_with(suffix))
            .map(|f| model_dir.join(f.file))
    };
    let runtime = files
        .iter()
        .find(|f| f.member.is_some())
        .map(|f| model_dir.join(f.file))?;
    Some((
        find("det.onnx")?,
        find("rec.onnx")?,
        find("dict.txt")?,
        runtime,
    ))
}

/// The installed files of the handwriting recogniser: model, its
/// configuration, runtime.
pub fn htr_files(model_dir: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    if !installed("htr", model_dir) {
        return None;
    }
    let files = pinned_for("htr");
    let find = |suffix: &str| {
        files
            .iter()
            .find(|f| f.detector == "htr" && f.file.ends_with(suffix))
            .map(|f| model_dir.join(f.file))
    };
    let runtime = files.iter().find(|f| f.detector == "runtime")?;
    Some((
        find("model.onnx")?,
        find("config.json")?,
        model_dir.join(runtime.file),
    ))
}

/// The installed files of the face detector: model, runtime.
pub fn face_files(model_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if !installed("face", model_dir) {
        return None;
    }
    let files = pinned_for("face");
    let model = files.iter().find(|f| f.detector == "face")?;
    let runtime = files.iter().find(|f| f.detector == "runtime")?;
    Some((model_dir.join(model.file), model_dir.join(runtime.file)))
}

/// The installed files of the face verifier: model, runtime.
pub fn face_verify_files(model_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if !installed("face-verify", model_dir) {
        return None;
    }
    let files = pinned_for("face-verify");
    let model = files.iter().find(|f| f.detector == "face-verify")?;
    let runtime = files.iter().find(|f| f.detector == "runtime")?;
    Some((model_dir.join(model.file), model_dir.join(runtime.file)))
}

/// The installed files of the signature detector: model, runtime.
pub fn signature_files(model_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if !installed("signature", model_dir) {
        return None;
    }
    let files = pinned_for("signature");
    let model = files.iter().find(|f| f.detector == "signature")?;
    let runtime = files.iter().find(|f| f.detector == "runtime")?;
    Some((model_dir.join(model.file), model_dir.join(runtime.file)))
}

/// The installed CUDA build of ONNX Runtime (`veilq models fetch gpu`), with
/// its providers beside it; `None` when not all of it is there.
pub fn gpu_runtime(model_dir: &Path) -> Option<PathBuf> {
    if !installed(GPU, model_dir) {
        return None;
    }
    pinned_for(GPU).first().map(|f| model_dir.join(f.file))
}

/// The installed PDFium library.
pub fn pdf_library(model_dir: &Path) -> Option<PathBuf> {
    if !installed("pdf", model_dir) {
        return None;
    }
    pinned_for("pdf").first().map(|f| model_dir.join(f.file))
}

/// The installed files of the NER detector: model, tokenizer, runtime.
pub fn ner_files(model_dir: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    if !installed("ner", model_dir) {
        return None;
    }
    let files = pinned_for("ner");
    let find = |suffix: &str| {
        files
            .iter()
            .find(|f| f.file.ends_with(suffix))
            .map(|f| model_dir.join(f.file))
    };
    let runtime = files
        .iter()
        .find(|f| f.member.is_some())
        .map(|f| model_dir.join(f.file))?;
    Some((find("model.onnx")?, find("tokenizer.json")?, runtime))
}

/// The SHA-256 of a file, as lower-case hex.
pub fn sha256_of(path: &Path) -> Result<String, Error> {
    let mut file = std::fs::File::open(path).map_err(|source| Error::Io {
        path: path.into(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(|source| Error::Io {
            path: path.into(),
            source,
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Installs `f` from `download` (the file the URL serves): checks its
/// SHA-256, extracts the member of an archive, and moves the result into
/// `model_dir`. A mismatch is an error and installs nothing.
pub fn install(f: &PinnedFile, download: &Path, model_dir: &Path) -> Result<PathBuf, Error> {
    let got = sha256_of(download)?;
    if got != f.sha256 {
        return Err(Error::ModelMismatch {
            file: f.name.into(),
            expected: f.sha256.into(),
            got,
        });
    }
    let target = model_dir.join(f.file);
    let dir = target.parent().expect("a file in a directory");
    std::fs::create_dir_all(dir).map_err(|source| Error::Io {
        path: dir.into(),
        source,
    })?;
    let tmp = target.with_extension("veilq-tmp");
    let io = |source| Error::Io {
        path: tmp.clone(),
        source,
    };
    match f.member {
        None => {
            std::fs::copy(download, &tmp).map_err(io)?;
        }
        Some(member) => {
            if !unpack(download, f.name, member, &tmp)? {
                let _ = std::fs::remove_file(&tmp);
                return Err(Error::Format(format!("{} has no {member}", f.name)));
            }
        }
    }
    std::fs::rename(&tmp, &target).map_err(|source| Error::Io {
        path: target.clone(),
        source,
    })?;
    Ok(target)
}

/// Writes `member` of the archive `archive` (a `.zip` or a Python wheel,
/// `.whl`, which is a zip, by its `name`, else a `.tar.gz`) to `out`;
/// `false` when the archive has no such member.
pub fn unpack(archive: &Path, name: &str, member: &str, out: &Path) -> Result<bool, Error> {
    let io = |source| Error::Io {
        path: out.to_path_buf(),
        source,
    };
    let mut target = std::fs::File::create(out).map_err(io)?;
    let file = std::fs::File::open(archive).map_err(|source| Error::Io {
        path: archive.into(),
        source,
    })?;
    if name.ends_with(".zip") || name.ends_with(".whl") {
        let mut zip = zip::ZipArchive::new(file).map_err(|e| Error::Format(e.to_string()))?;
        let Ok(mut m) = zip.by_name(member) else {
            return Ok(false);
        };
        std::io::copy(&mut m, &mut target).map_err(io)?;
        return Ok(true);
    }
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in tar.entries().map_err(io)? {
        let mut entry = entry.map_err(io)?;
        if entry.path().map_err(io)?.to_string_lossy() == member {
            std::io::copy(&mut entry, &mut target).map_err(io)?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// The folder that stands for `%LOCALAPPDATA%` on Windows, once set.
static LOCAL_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Puts the models under `dir` instead of `%LOCALAPPDATA%` on Windows: a
/// veilq in an MSIX package names its package's own folder, which every
/// process it starts sees as well (ADR-0039). The first call wins.
pub fn set_local_data(dir: PathBuf) {
    let _ = LOCAL_DATA.set(dir);
}

/// The folder set with [`set_local_data`], if one was.
pub(crate) fn local_data() -> Option<PathBuf> {
    LOCAL_DATA.get().cloned()
}

/// Where models live: `VEILQ_MODEL_DIR`, else the user's cache directory.
pub fn model_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VEILQ_MODEL_DIR") {
        return PathBuf::from(dir);
    }
    let base = if cfg!(windows) {
        LOCAL_DATA
            .get()
            .cloned()
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir)
        .join("veilq")
        .join("models")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_required_model_that_is_missing_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_required(&["pattern".into(), "verifier".into()], dir.path()).is_ok());
        assert!(matches!(
            check_required(&["ner".into()], dir.path()),
            Err(Error::ModelMissing { detector, .. }) if detector == "ner"
        ));
    }

    #[test]
    fn urls_are_complete() {
        for f in PINNED {
            let u = f.url();
            // The hosts a download may come from; PyPI's files host for
            // ONNX Runtime's wheels only (ADR-0079), its GPU build included
            // (ADR-0094).
            assert!(
                u.starts_with("https://github.com/")
                    || u.starts_with("https://huggingface.co/")
                    || (u.starts_with("https://files.pythonhosted.org/packages/")
                        && (f.detector == "runtime" || f.detector == GPU)
                        && f.name.ends_with(".whl")),
                "{u}"
            );
            assert_eq!(f.sha256.len(), 64);
        }
    }

    #[test]
    fn the_gpu_build_is_one_wheel_per_platform_with_the_runtime_first() {
        for (os, arch) in [("windows", "x86_64"), ("linux", "x86_64")] {
            let files: Vec<_> = PINNED
                .iter()
                .filter(|f| f.detector == GPU && f.target == Some((os, arch)))
                .collect();
            assert_eq!(files.len(), 3, "{os}");
            // One download for all three (fetch keeps it until the last).
            assert!(files.iter().all(|f| f.name == files[0].name));
            // The runtime first, its providers in the same folder.
            assert!(
                files[0].file.contains("onnxruntime.")
                    || files[0].file.ends_with("libonnxruntime.so")
            );
            let dir = Path::new(files[0].file).parent();
            assert!(files.iter().all(|f| Path::new(f.file).parent() == dir));
            assert!(files.iter().any(|f| f.file.contains("providers_cuda")));
            assert!(files.iter().any(|f| f.file.contains("providers_shared")));
        }
        // No GPU build on other platforms: macOS uses CoreML from the
        // pinned runtime, nothing to fetch.
        assert!(PINNED.iter().all(|f| f.detector != GPU
            || matches!(
                f.target,
                Some(("windows", "x86_64")) | Some(("linux", "x86_64"))
            )));
    }

    #[test]
    fn a_download_that_does_not_match_installs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.onnx");
        std::fs::write(&fake, b"not the model").unwrap();
        let f = &PINNED[0];
        assert!(matches!(
            install(f, &fake, dir.path()),
            Err(Error::ModelMismatch { .. })
        ));
        assert!(!dir.path().join(f.file).exists());
    }

    #[test]
    fn an_archive_member_is_extracted() {
        let dir = tempfile::tempdir().unwrap();
        // A zip with the member, pinned by its own hash for the test.
        let zip_path = dir.path().join("rt.zip");
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            w.start_file(
                "rt/lib/onnxruntime.dll",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(b"library").unwrap();
            w.finish().unwrap();
        }
        let sha = sha256_of(&zip_path).unwrap();
        let f = PinnedFile {
            detector: "ner",
            file: "rt/onnxruntime.dll",
            base: "file:",
            name: "rt.zip",
            sha256: Box::leak(sha.into_boxed_str()),
            member: Some("rt/lib/onnxruntime.dll"),
            target: None,
        };
        let out = install(&f, &zip_path, dir.path()).unwrap();
        assert_eq!(std::fs::read(out).unwrap(), b"library");

        // A Python wheel is a zip by another name (ADR-0079).
        let wheel = dir.path().join("rt-1.0-cp312-cp312-win_amd64.whl");
        std::fs::copy(&zip_path, &wheel).unwrap();
        let out = dir.path().join("from-wheel.dll");
        assert!(
            unpack(
                &wheel,
                "rt-1.0-cp312-cp312-win_amd64.whl",
                "rt/lib/onnxruntime.dll",
                &out
            )
            .unwrap()
        );
        assert_eq!(std::fs::read(out).unwrap(), b"library");
    }
}
