/// <reference types="vite/client" />
import wasmLocation from '@jitl/quickjs-wasmfile-release-sync/wasm?url';
import variant from '@jitl/quickjs-wasmfile-release-sync';
import { newQuickJSWASMModuleFromVariant, newVariant } from 'quickjs-emscripten-core';
import type { ToolRequest } from './menuRuntime';

// Only QuickJS interprets downloaded code. No browser functions are bound into the VM.
async function evaluate({ sources, code, input }: ToolRequest) {
  const engine = await newQuickJSWASMModuleFromVariant(newVariant(variant, { wasmLocation }));
  const runtime = engine.newRuntime();
  runtime.setMemoryLimit(48 * 1024 * 1024);
  runtime.setMaxStackSize(512 * 1024);
  const deadline = Date.now() + 1800;
  runtime.setInterruptHandler(() => Date.now() > deadline);
  runtime.setModuleLoader(name => {
    if (!Object.hasOwn(sources, name)) throw new Error('Unsupported import: ' + name);
    return sources[name];
  });
  const vm = runtime.newContext();
  try {
    const names = Object.keys(sources);
    const imports = names.map((name, i) => 'import * as lib' + i + ' from ' + JSON.stringify(name) + ';').join('\n');
    const entries = names.map((name, i) => '[' + JSON.stringify(name) + ']:lib' + i);
    const program = `${imports}
      const libs = {${entries.join(',')}};
      globalThis.runTool = async ({fields,rows}) => {
        ${code}
      };`;
    vm.unwrapResult(vm.evalCode(program, 'menu.mjs', { type: 'module' })).dispose();
    if (!input) {
      const fn = vm.getProp(vm.global, 'runTool');
      try {
        if (vm.typeof(fn) !== 'function') throw new Error('Failed to initialize the library');
      } finally { fn.dispose(); }
      return {};
    }
    // Parse user data as JSON instead of interpolating it as executable expressions.
    const data = JSON.stringify(JSON.stringify(input));
    const task = vm.unwrapResult(vm.evalCode(`runTool(JSON.parse(${data})).then(value => JSON.stringify(value))`, 'run.js'));
    try {
      vm.unwrapResult(runtime.executePendingJobs(5000));
      const state = vm.getPromiseState(task);
      if (state.type === 'pending') throw new Error('Unresolved tool result');
      const output = vm.unwrapResult(state);
      try {
        const json = vm.getString(output);
        if (json.length > 512000) throw new Error('Output too large');
        return JSON.parse(json);
      } finally { output.dispose(); }
    } finally { task.dispose(); }
  } finally {
    vm.dispose();
    runtime.dispose();
  }
}

self.onmessage = (event: MessageEvent<ToolRequest>) => {
  void evaluate(event.data).then(result => self.postMessage({ result }), error => {
    self.postMessage({ error: String(error).slice(0, 300) });
  });
};
