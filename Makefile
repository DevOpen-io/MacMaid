SHELL := /bin/sh
.SHELLFLAGS := -eu -c
.DEFAULT_GOAL := build

CARGO ?= cargo

.PHONY: help build build-app dmg install prod-install test check run clean

help: ## Show available commands
	@printf "MacMaid desktop workflow\n\n"
	@grep -E '^[a-zA-Z0-9_-]+:.*?## .*$$' $(MAKEFILE_LIST) | sort | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-24s %s\n", $$1, $$2}'

build: ## Build the Rust workspace
	$(CARGO) build --release --workspace

build-app: ## Build the macOS application bundle
	./scripts/build-macos-app.sh

dmg: build-app ## Create the release DMG
	./scripts/create-dmg.sh build/macos-app/MacMaid.app build/macos-app/MacMaid.dmg

install: ## Build and install MacMaid.app into ~/Applications
	sh scripts/prod-install.sh

prod-install: install ## Alias for install

test: ## Run the complete test suite
	$(CARGO) test --workspace

check: ## Run formatting, Clippy and tests
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings
	$(CARGO) test --workspace

run: build-app ## Build and launch the macOS GUI application
	open "build/macos-app/MacMaid.app"

clean: ## Remove build artifacts
	$(CARGO) clean
	rm -rf build dist
