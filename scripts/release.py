"""Build a local versioned runtime. Registry publication is intentionally separate."""
import os
import re
import sys

import dev


def image(version):
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?", version):
        raise SystemExit("Expected a version such as 0.1.0-rc1")
    return f"{dev.PROJECT}-movies:{version}"


def build(version):
    tag = image(version)
    dev.bootstrap()
    dev.run("docker", "build", "--target", "release", "--build-arg", f"VERSION={version}",
            "--build-arg", f"REVISION={os.environ.get('GITHUB_SHA', '')}",
            "--build-arg", f"CACHE_SCOPE={dev.PROJECT}", "--build-arg", f"SERVICE_UID={os.getuid()}",
            "--build-arg", f"SERVICE_GID={os.getgid()}", "-t", tag, "-f", "docker/Dockerfile", ".")
    print(tag)


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] != "build" or os.getuid() == 0:
        raise SystemExit("Run make release-image VERSION=... as the non-root service account.")
    build(sys.argv[2])
