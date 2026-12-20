# MicroEmpires build orchestration.
SHELL := /bin/bash
CARGO := source ~/.cargo/env 2>/dev/null; cargo

.PHONY: build wasm test fmt art serve dist clean

wasm:
	$(CARGO) build --release --target wasm32-unknown-unknown -p engine-wasm
	mkdir -p web
	cp -f target/wasm32-unknown-unknown/release/engine_wasm.wasm web/engine.wasm

build: wasm
	$(CARGO) build --release -p engine

test:
	$(CARGO) test --release -p engine

fmt:
	$(CARGO) fmt --all
	git ls-files '*.rs' | xargs -r sed -i 's/[ \t]*$$//'

art:
	node scripts/thb-port/port.mjs

serve:
	python3 -m http.server 8080 --directory web

dist: wasm
	rm -rf dist
	mkdir -p dist
	cp -r web/. dist/
	touch dist/.nojekyll

clean:
	$(CARGO) clean
	rm -rf dist web/engine.wasm
