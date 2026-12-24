"""Скачать PDFium (рендер PDF для окна программы) в папку dist/.

Использование: python scripts/fetch-pdfium.py [windows|linux]
Результат: dist/pdfium.dll (или dist/libpdfium.so)
"""
import os, shutil, sys, tarfile, tempfile, urllib.request

# Сборка PDFium от bblanchon/pdfium-binaries. Версия совпадает с привязками
# pdfium-render (фича pdfium_latest = pdfium_8125).
PDFIUM_RELEASE = "chromium/8125"

target = sys.argv[1] if len(sys.argv) > 1 else ("windows" if os.name == "nt" else "linux")
arch = {"windows": "win-x64", "linux": "linux-x64"}[target]
member = "bin/pdfium.dll" if target == "windows" else "lib/libpdfium.so"
dist = os.path.join(os.path.dirname(__file__), "..", "dist")
os.makedirs(dist, exist_ok=True)

url = f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_RELEASE}/pdfium-{arch}.tgz"
with tempfile.TemporaryDirectory() as tmp:
    tgz = os.path.join(tmp, "pdfium.tgz")
    urllib.request.urlretrieve(url, tgz)
    with tarfile.open(tgz) as t:
        src = t.extractfile(member)
        with open(os.path.join(dist, os.path.basename(member)), "wb") as dst:
            shutil.copyfileobj(src, dst)
# На серверах GitHub вывод в Windows идёт в cp1252, кириллица в неё не помещается.
sys.stdout.reconfigure(encoding="utf-8")
print("готово:", os.path.abspath(dist))
