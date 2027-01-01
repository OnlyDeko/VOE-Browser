"""Kopiert ffmpeg/ffprobe und alle Homebrew-Bibliotheken in die .app und biegt die Pfade um."""
import os, shutil, subprocess, sys

app = sys.argv[1]
macos = os.path.join(app, "Contents/MacOS")
libs = os.path.join(app, "Contents/Frameworks")
os.makedirs(libs, exist_ok=True)
PREFIX = "/opt/homebrew"

def run(*a):
    return subprocess.run(a, check=True, capture_output=True, text=True).stdout

def resolve(ref, origin):
    if ref.startswith("@loader_path"):
        ref = ref.replace("@loader_path", os.path.dirname(origin), 1)
    elif ref.startswith("@rpath/"):
        for base in (os.path.dirname(origin), PREFIX + "/lib"):
            if os.path.exists(os.path.join(base, ref[7:])):
                return os.path.realpath(os.path.join(base, ref[7:]))
        sys.exit(f"nicht gefunden: {ref} (aus {origin})")
    elif not ref.startswith(PREFIX):
        return None  # Systembibliothek
    return os.path.realpath(ref)

done = {}  # Quelle -> Ziel

def add(src, dst):
    done[src] = dst
    shutil.copy(src, dst)
    os.chmod(dst, 0o755)
    changes = []
    for line in run("otool", "-L", src).splitlines()[1:]:
        ref = line.split(" (")[0].strip()
        dep = resolve(ref, src)
        if dep is None or dep == src:
            continue
        name = os.path.basename(dep)
        if dep not in done:
            add(dep, os.path.join(libs, name))
        changes += ["-change", ref, "@executable_path/../Frameworks/" + name]
    if dst.startswith(libs):
        changes += ["-id", "@executable_path/../Frameworks/" + os.path.basename(dst)]
    if changes:
        run("install_name_tool", *changes, dst)

for tool in ("ffmpeg", "ffprobe"):
    add(os.path.realpath(f"{PREFIX}/bin/{tool}"), os.path.join(macos, tool))
for dst in done.values():
    run("codesign", "--force", "--sign", "-", dst)
print(len(done), "Dateien fuer ffmpeg eingepackt")
