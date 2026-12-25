"""Local development commands, scoped to the current checkout."""

import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

from jellyfin import Jellyfin


ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / ".dev"
PROJECT = "drewh-" + hashlib.sha256(os.fsencode(ROOT)).hexdigest()[:12]
TEST_CACHE = PROJECT + "_blood-tests"
COMPOSE = ["docker", "compose", "-p", PROJECT, "-f", "compose.yaml"]
SERVICES = {"movies": ("Drewh Movies", 47919), "jellyfin": ("Jellyfin", 8096),
            "prowlarr": ("Prowlarr", 9696)}


def run(*args, capture=False):
    result = subprocess.run(args, check=True, text=True, stdout=subprocess.PIPE if capture else None)
    if capture:
        return result.stdout.strip()


def compose(*args, **kwargs):
    return run(*COMPOSE, *args, **kwargs)


def bootstrap():
    # Git worktrees share the superproject but each needs its own submodule checkout.
    run("git", "submodule", "update", "--init", "--", "vendor/btorrent")


def prepare_storage():
    DATA.mkdir(mode=0o700, exist_ok=True)
    for directory in ("data/config", "data/downloads", "data/libraries",
                      "jellyfin/config", "jellyfin/cache", "prowlarr"):
        (DATA / directory).mkdir(parents=True, exist_ok=True)
    config = DATA / "data/config/config.yaml"
    original = "updates: off\ndownloads:\n  dir: /data/downloads\n"
    if not config.exists() or config.read_text() == original:
        config.write_text(original + "jellyfin:\n  url: http://jellyfin:8096\n  api_key_env: JELLYFIN_API_KEY\n  library_path: /media\n")


def address(service):
    return compose("--profile", "prowlarr", "port", service, str(SERVICES[service][1]), capture=True)


def url(service):
    port = address(service).rsplit(":", 1)[1]
    # Browsers scope cookies by hostname, independent of the port.
    return f"http://{service}-{PROJECT}.localhost:{port}"


def status():
    running = compose("--profile", "prowlarr", "ps", "--services", "--status", "running", capture=True).splitlines()
    print(f"\nDrewh Movies • {PROJECT}\nStorage: {DATA}")
    if not running:
        print("Stopped. Run make dev to start.")
    for service, (label, _) in SERVICES.items():
        if service in running:
            print(f"{label:14} {url(service)}")


def smoke():
    compose("exec", "-T", "movies", "torrential", "jellyfin", "status")
    for command in ("users", "libraries"):
        result = compose("exec", "-T", "movies", "torrential", "jellyfin", command, "--json", capture=True)
        if not isinstance(json.loads(result)[command], list):
            sys.exit(f"Unexpected Jellyfin {command} response")
    for service, path, expected in (("movies", "/login", b"Drewh Movies"),
                                    ("jellyfin", "/health", b"Healthy")):
        host, port = address(service).rsplit(":", 1)
        if host != "127.0.0.1":
            sys.exit(f"Unexpected public binding: {host}")
        conn = http.client.HTTPConnection(host, int(port), timeout=10)
        try:
            conn.request("GET", path, headers={"Host": f"{service}-{PROJECT}.localhost:{port}"})
            response = conn.getresponse()
            if response.status != 200 or expected not in response.read():
                sys.exit(f"Unexpected response from {service}{path}: HTTP {response.status}")
            if service == "movies":
                conn.request("GET", "/api/jobs", headers={"Cookie": "torrential_device=retired"})
                denied = conn.getresponse()
                if denied.status != 401:
                    sys.exit("A request without a valid session must return HTTP 401")
                denied.read()
        finally:
            conn.close()
    # Verify the actual mounts from both service accounts, including write protection.
    name = f".probe-{secrets.token_hex(12)}"
    try:
        compose("exec", "-T", "movies", "sh", "-ec", f"""
            curl -fsS http://jellyfin:8096/health >/dev/null
            echo probe > /data/downloads/{name}
            ln /data/downloads/{name} /data/libraries/{name}
        """)
        compose("exec", "-T", "jellyfin", "sh", "-ec", f"""
            test "$(cat /media/{name})" = probe
            test ! -w /media/{name}
        """)
    finally:
        for directory in ("libraries", "downloads"):
            (DATA / "data" / directory / name).unlink(missing_ok=True)
    print("Sign-in page and Jellyfin reachable; anonymous access denied; hardlink visible and read-only.")


def integration(image):
    """Run destructive tests only against a fresh server with memory-backed storage."""
    services = json.loads(compose("config", "--format", "json", capture=True))["services"]
    with tempfile.TemporaryDirectory(dir=DATA) as folder:
        server = run("docker", "run", "-d", "--rm", "-p", "127.0.0.1::8096",
                     "--tmpfs", "/config", "--tmpfs", "/cache", "--tmpfs", "/media",
                     services["jellyfin"]["image"], capture=True)
        try:
            api = Jellyfin(run("docker", "port", server, "8096/tcp", capture=True))
            deadline = time.monotonic() + 150
            while time.monotonic() < deadline:
                try:
                    info = api.request("/System/Info/Public")
                    if isinstance(info, dict) and "StartupWizardCompleted" in info:
                        break
                except (OSError, http.client.HTTPException, SystemExit):
                    pass
                time.sleep(1)
            else:
                sys.exit("Disposable Jellyfin did not start within 150 seconds")
            api.setup(Path(folder), "test")
            directory = "/media/Private & Test"
            run("docker", "exec", server, "mkdir", directory)
            run("docker", "exec", server, "/usr/lib/jellyfin-ffmpeg/ffmpeg", "-loglevel", "error",
                "-f", "lavfi", "-i", "testsrc=size=160x90:duration=2:rate=10",
                "-pix_fmt", "yuv420p", "-c:v", "libx264", directory + "/Probe (2025).mp4")
            run("docker", "run", "--rm", "--network", "container:" + server,
                "-v", f"{folder}:/test:ro", "-e", "DREWH_TEST_SECRETS=/test",
                "-e", "BLOOD_NO_VERDICT_CACHE=1", image, "blood", "test", "pkg/jellyfin", "--timeout", "90")
            key = (Path(folder) / "secrets/jellyfin-key").read_text().strip()
            if ([u["Name"] for u in api.request("/Users", token=key)] != ["drew"]
                    or api.request("/Library/VirtualFolders", token=key)):
                sys.exit("Jellyfin test left users or libraries behind")
        finally:
            run("docker", "rm", "-f", server, capture=True)


def main(command):
    os.chdir(ROOT)
    os.environ.update(DEV_UID=str(os.getuid()), DEV_GID=str(os.getgid()))
    if DATA.is_symlink():
        sys.exit("Refusing to use a symlink for .dev")
    if command == "dev":
        bootstrap()
        prepare_storage()
        try:
            compose("up", "--wait", "--wait-timeout", "150", "jellyfin")
            Jellyfin(address("jellyfin")).setup(DATA, PROJECT)
            os.environ["JELLYFIN_PUBLIC_URL"] = url("jellyfin")
            compose("up", "--build", "--wait", "--wait-timeout", "150")
        except subprocess.CalledProcessError:
            print("Startup failed. Run make logs to inspect this workspace's services.", file=sys.stderr)
            raise
        compose("exec", "-T", "movies", "torrential", "jellyfin", "status")
        compose("exec", "-T", "movies", "torrential", "admin", "bootstrap", "drew")
        status()
        print("Sign in as drew with your Jellyfin password.")
    elif command in ("test", "jellyfin-test"):
        bootstrap()
        run(sys.executable, "-B", "scripts/test_jellyfin.py")
        image = PROJECT + "-tests"
        run("docker", "build", "-f", "docker/dev.Dockerfile", "--target", "build",
            "--build-arg", f"CACHE_SCOPE={PROJECT}", "-t", image, ".")
        if command == "jellyfin-test":
            DATA.mkdir(mode=0o700, exist_ok=True)
            return integration(image)
        # Several Blood suites still read recorded fixtures from these paths.
        fixtures = []
        for package in ("core", "daemon", "search"):
            path = f"crates/{package}/tests/fixtures"
            fixtures.extend(["-v", f"{ROOT}/{path}:/src/{path}:ro"])
        # Permission tests must observe mode 000 even inside the build container.
        # Bound peak compiler memory when the dev services share a small Docker VM.
        # Reuse compiled test objects, but never reuse test results.
        run("docker", "run", "--rm", "--cap-drop=DAC_OVERRIDE", "--cap-drop=DAC_READ_SEARCH",
            "-v", f"{TEST_CACHE}:/src/.blood/store-main",
            "-e", "BLOOD_NO_VERDICT_CACHE=1", "-e", "BLOOD_JOBS=3", *fixtures, image, "sh", "-ec",
            "pkg/check.sh\n"
            "blood test pkg/daemon\n"
            "blood test pkg/core pkg/web pkg/search pkg/torrents pkg/host pkg/tui pkg/fetch pkg/jellyfin pkg/auth pkg/library")
    elif command in ("jellyfin-status", "jellyfin-users", "jellyfin-libraries"):
        compose("exec", "-T", "movies", "torrential", "jellyfin", command.split("-")[1])
    elif command == "status":
        status()
    elif command == "logs":
        compose("--profile", "prowlarr", "logs", "-f")
    elif command == "smoke":
        smoke()
    elif command in ("down", "reset"):
        if command == "reset" and os.getenv("CONFIRM") != "1":
            sys.exit(f"To delete {PROJECT}'s state and {DATA} including all downloads, run make reset CONFIRM=1")
        flags = ["--volumes"] if command == "reset" else []
        compose("--profile", "prowlarr", "down", *flags)
        if command == "reset":
            if TEST_CACHE in run("docker", "volume", "ls", "-q", capture=True).splitlines():
                run("docker", "volume", "rm", TEST_CACHE)
            if DATA.exists():
                shutil.rmtree(DATA)
    else:
        sys.exit(f"Unknown command: {command}")


if __name__ == "__main__":
    try:
        main(sys.argv[1])
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
