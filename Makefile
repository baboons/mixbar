export MACOSX_DEPLOYMENT_TARGET := 14.2

# Where `make install` links the CLI: Homebrew's bin if writable, else /usr/local/bin.
BIN_DIR ?= $(shell if [ -w /opt/homebrew/bin ]; then echo /opt/homebrew/bin; else echo /usr/local/bin; fi)

.PHONY: all app cli test install uninstall raycast icon screenshots clean

all: app

app: ## Build build/Mixbar.app (Rust engine + Swift menu bar app + bundled CLI)
	./scripts/build-app.sh

cli: ## Build just the CLI (target/release/mixbar)
	cargo build --release -p mixbar-cli

test: ## Rust unit tests + Raycast type-check and lint
	cargo test --workspace
	cd raycast && npx tsc --noEmit && npx eslint src

install: app ## Install to /Applications, link the CLI and launch
	-pkill -x Mixbar
	rm -rf /Applications/Mixbar.app
	cp -R build/Mixbar.app /Applications/
	ln -sf /Applications/Mixbar.app/Contents/Helpers/mixbar $(BIN_DIR)/mixbar
	open /Applications/Mixbar.app
	@echo "Installed. CLI: $(BIN_DIR)/mixbar"

uninstall: ## Remove the app and CLI link (settings stay in ~/Library/Application Support/Mixbar)
	-pkill -x Mixbar
	rm -rf /Applications/Mixbar.app
	rm -f $(BIN_DIR)/mixbar

raycast: ## Add the extension to Raycast (stop with Ctrl-C once its commands show up; they stay)
	cd raycast && npm install && npm run dev

icon: ## Re-render the app, Raycast and README icons
	swift scripts/make-icon.swift apps/macos/Resources
	cp apps/macos/Resources/icon-512.png raycast/assets/icon.png
	cp apps/macos/Resources/icon-512.png docs/icon.png

screenshots: ## Render the README screenshots from demo data (never touches real apps)
	cd apps/macos && swift build -c release
	for a in light dark; do apps/macos/.build/release/Mixbar --demo --snapshot docs/menu-$$a.png --appearance $$a; done

clean:
	cargo clean
	rm -rf build apps/macos/.build raycast/dist
