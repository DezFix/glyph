"""Скачать ONNX Runtime, базовые OCR-модели (PyPI) и PDFium в папку dist/.

Использование: python scripts/fetch-runtime.py [windows|linux] [--only-pdfium]
Результат:
  dist/onnxruntime.dll (или libonnxruntime.so)
  dist/models/det.onnx, dist/models/rec.onnx   (PP-OCRv3: латиница + китайский)
  dist/pdfium.dll (или libpdfium.so)           рендер PDF для окна программы

Кириллическую модель распознавания (rec.onnx + rec_dict.txt) пока нужно
положить в dist/models вручную — см. README.
"""
import glob, os, shutil, subprocess, sys, tarfile, tempfile, urllib.request, zipfile

ORT_VERSION = "1.32.0"
MODELS_PKG = "rapidocr_onnxruntime==1.2.3"

# Сборка PDFium от bblanchon/pdfium-binaries. Версия совпадает с привязками
# pdfium-render (фича pdfium_latest = pdfium_8125).
PDFIUM_RELEASE = "chromium/8125"

args = [a for a in sys.argv[1:] if not a.startswith("--")]
only_pdfium = "--only-pdfium" in sys.argv
target = args[0] if args else ("windows" if os.name == "nt" else "linux")
platform = {"windows": "win_amd64", "linux": "manylinux_2_28_x86_64"}[target]
dist = os.path.join(os.path.dirname(__file__), "..", "dist")
os.makedirs(os.path.join(dist, "models"), exist_ok=True)



def fetch_pdfium():
    arch = {"windows": "win-x64", "linux": "linux-x64"}[target]
    url = f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_RELEASE}/pdfium-{arch}.tgz"
    member = "bin/pdfium.dll" if target == "windows" else "lib/libpdfium.so"
    with tempfile.TemporaryDirectory() as tmp:
        tgz = os.path.join(tmp, "pdfium.tgz")
        urllib.request.urlretrieve(url, tgz)
        with tarfile.open(tgz) as t:
            src = t.extractfile(member)
            with open(os.path.join(dist, os.path.basename(member)), "wb") as dst:
                shutil.copyfileobj(src, dst)


if not only_pdfium:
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
fetch_pdfium()
print("готово:", os.path.abspath(dist))
