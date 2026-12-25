.PHONY: dev status logs test smoke down reset jellyfin-test jellyfin-status jellyfin-users jellyfin-libraries
dev status logs test smoke down reset jellyfin-test jellyfin-status jellyfin-users jellyfin-libraries:
	@python3 -B scripts/dev.py $@

.PHONY: auth-test
auth-test:
	@python3 -B scripts/test_auth.py

.PHONY: isolation-test
isolation-test:
	@python3 -B scripts/test_isolation.py

.PHONY: phase-test
phase-test:
	@uv run --no-project --with playwright python -B scripts/test_phases.py $(PHASE)
	@if [ "$(PHASE)" = 10 ]; then $(MAKE) release-test; fi

VERSION ?= 0.1.0-rc1
.PHONY: release-image release-test
release-image:
	@python3 -B scripts/release.py build "$(VERSION)"

release-test: release-image
	@python3 -B scripts/test_release.py "$(VERSION)"
