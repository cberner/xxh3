#!/usr/bin/env python3
"""Runs a WASI module with wasmtime (pip install wasmtime): wasm.py MODULE ARGS..."""
import sys
from wasmtime import Config, Engine, Linker, Module, Store, WasiConfig, ExitTrap

config = Config()
config.wasm_simd = True
config.cranelift_opt_level = "speed"
engine = Engine(config)
wasi = WasiConfig()
wasi.argv = sys.argv[1:]
wasi.inherit_stdout()
wasi.inherit_stderr()
wasi.preopen_dir(".", ".")
store = Store(engine)
store.set_wasi(wasi)
linker = Linker(engine)
linker.define_wasi()
instance = linker.instantiate(store, Module.from_file(engine, sys.argv[1]))
try:
    instance.exports(store)["_start"](store)
except ExitTrap as e:
    sys.exit(e.code)
