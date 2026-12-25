.PHONY: dev status logs test smoke down reset jellyfin-test jellyfin-status jellyfin-users jellyfin-libraries
dev status logs test smoke down reset jellyfin-test jellyfin-status jellyfin-users jellyfin-libraries:
	@python3 -B scripts/dev.py $@

.PHONY: auth-test
auth-test:
	@python3 -B scripts/test_auth.py

.PHONY: isolation-test
isolation-test:
	@python3 -B scripts/test_isolation.py
