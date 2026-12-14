.DEFAULT_GOAL := help
SHELL := bash

CARGO ?= cargo
PYTHON ?= python3
MSRV ?= 1.85.0
GIT_CLIFF ?= git-cliff
DOCKER ?= docker
IMAGE ?= artclean
TAG ?= local

.PHONY: help build dist changelog ci test test-versioning test-msrv check fmt docker-build clean

help: ## Show available commands
	@awk 'BEGIN { FS = ":.*## " } /^[a-z-]+:.*## / { printf "  make %-14s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

build: ## Build the release binary
	$(CARGO) build --release --locked

dist: build ## Package the host binary and checksum in dist/ (Python 3.11+)
	$(PYTHON) scripts/package.py

changelog: ## Generate dist/CHANGELOG.md with git-cliff
	mkdir -p dist
	$(GIT_CLIFF) --offline --config cliff.toml --output dist/CHANGELOG.md

ci: test check test-versioning test-msrv ## Run all CI checks (Python 3.11+ and minimum Rust toolchain)

test: ## Run unit and integration tests
	$(CARGO) test --locked

test-versioning: ## Run release versioning tests (Python 3.11+)
	$(PYTHON) -m unittest discover -s tests -p 'test_release_version.py'

test-msrv: ## Test with the minimum Rust toolchain (MSRV=1.85.0)
	$(CARGO) +$(MSRV) test --locked

check: ## Check formatting and run Clippy
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --locked --all-targets -- -D warnings

fmt: ## Format Rust code
	$(CARGO) fmt --all

docker-build: ## Build the non-root scratch image (IMAGE=artclean TAG=local)
	$(DOCKER) build -t $(IMAGE):$(TAG) .

clean: ## Remove this project's Cargo build outputs
	$(CARGO) clean
