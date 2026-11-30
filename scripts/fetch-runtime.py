"""Скачать ONNX Runtime и базовые OCR-модели из PyPI в папку dist/.

Использование: python scripts/fetch-runtime.py [windows|linux]
Результат:
  dist/onnxruntime.dll (или libonnxruntime.so)
  dist/models/det.onnx, dist/models/rec.onnx   (PP-OCRv3: латиница + китайский)

Кириллическую модель распознавания (rec.onnx + rec_dict.txt) пока нужно
положить в dist/models вручную — см. README.
"""
import glob, os, shutil, subprocess, sys, tempfile, zipfile

ORT_VERSION = "1.32.0"
MODELS_PKG = "rapidocr_onnxruntime==1.2.3"

target = sys.argv[1] if len(sys.argv) > 1 else ("windows" if os.name == "nt" else "linux")
platform = {"windows": "win_amd64", "linux": "manylinux_2_28_x86_64"}[target]
dist = os.path.join(os.path.dirname(__file__), "..", "dist")
os.makedirs(os.path.join(dist, "models"), exist_ok=True)

with tempfile.TemporaryDirectory() as tmp:
    pip = [sys.executable, "-m", "pip", "download", "--no-deps", "-q", "-d", tmp]
    subprocess.check_call(pip + ["--only-binary=:all:", "--platform", platform,
                                 "--python-version", "3.12", f"onnxruntime=={ORT_VERSION}"])
    subprocess.check_call(pip + [MODELS_PKG])
    for whl in glob.glob(os.path.join(tmp, "*.whl")):
        with zipfile.ZipFile(whl) as z:
            for name in z.namelist():
                base = os.path.basename(name)
                if name.startswith("onnxruntime/capi/") and (
                    base == "onnxruntime.dll" or base.startswith("libonnxruntime.so.")
                ):
                    out = "onnxruntime.dll" if base.endswith(".dll") else "libonnxruntime.so"
                    with z.open(name) as src, open(os.path.join(dist, out), "wb") as dst:
                        shutil.copyfileobj(src, dst)
                for kind in ("det", "rec"):
                    if base == f"ch_PP-OCRv3_{kind}_infer.onnx":
                        with z.open(name) as src, open(os.path.join(dist, "models", f"{kind}.onnx"), "wb") as dst:
                            shutil.copyfileobj(src, dst)
print("готово:", os.path.abspath(dist))
