// Stands in for `osascript -l JavaScript -e SCRIPT ARG...` on machines without macOS: runs the real
// embedded JXA helper against a small CoreGraphics model kept in $MOCK_DISPLAYS (JSON).
//
// The model is strict where the bridge is: arguments must match the signature given to bindFunction,
// buffers are written through pointers, and a configuration handle is an opaque 64-bit integer.
// It proves the helper's logic, not that macOS behaves this way; `selftest` on a real Mac does that.
'use strict';
const fs = require('fs');
const vm = require('vm');

const stateFile = process.env.MOCK_DISPLAYS;
const model = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
const failing = (process.env.MOCK_FAIL || '').split(',');
const log = process.env.MOCK_LOG;
const record = line => { if (log) fs.appendFileSync(log, line + '\n'); };

const argv = process.argv.slice(2);
if (argv[0] !== '-l' || argv[1] !== 'JavaScript' || argv[2] !== '-e') throw new Error('unexpected osascript arguments');
const script = argv[3];
const args = argv.slice(4);
record('osascript ' + args[0]);

class Pointer { constructor(bytes) { this.bytes = bytes; } }
const data = length => {
    const bytes = Buffer.alloc(length);
    return { mutableBytes: new Pointer(bytes), base64EncodedStringWithOptions: () => ({ js: bytes.toString('base64') }) };
};

const HANDLE = 0x600003a1c2d0;
const online = () => model.displays.filter(d => d.online !== false);
const find = id => online().find(d => d.id === id);
const modeOf = d => d.modes.find(m => m.id === d.mode);
const modeAt = pointer => model.displays.flatMap(d => d.modes).find(m => 0x7f0000000000 + m.id * 16 === pointer);
const pointerTo = mode => 0x7f0000000000 + mode.id * 16;
const shown = d => (d.mirrors ? find(d.mirrors) : d);
let pending = null;
let modeList = [];

const natives = {
    CGGetOnlineDisplayList(max, list, count) {
        online().slice(0, max).forEach((d, i) => list.bytes.writeUInt32LE(d.id, i * 4));
        count.bytes.writeUInt32LE(online().length, 0);
        return 0;
    },
    CGBeginDisplayConfiguration(slot) {
        slot.bytes.writeBigUInt64LE(BigInt(HANDLE));
        pending = JSON.parse(JSON.stringify(model.displays));
        return 0;
    },
    CGCancelDisplayConfiguration(config) { record('cancel'); pending = null; return config === HANDLE ? 0 : 1001; },
    CGCompleteDisplayConfiguration(config, option) {
        if (config !== HANDLE || !pending) return 1001;
        if (option !== 1) throw new Error('only kCGConfigureForSession is allowed, got ' + option);
        record('complete');
        model.displays = pending;
        fs.writeFileSync(stateFile, JSON.stringify(model));
        return 0;
    },
    CGConfigureDisplayOrigin(config, id, x, y) {
        record(`origin ${id} ${x} ${y}`);
        Object.assign(pending.find(d => d.id === id), { x, y });
        return config === HANDLE ? 0 : 1001;
    },
    CGConfigureDisplayMirrorOfDisplay(config, id, master) {
        record(`mirror ${id} ${master}`);
        pending.find(d => d.id === id).mirrors = master;
        return config === HANDLE ? 0 : 1001;
    },
    CGConfigureDisplayWithDisplayMode(config, id, mode) {
        record(`mode ${id} ${modeAt(mode).id}`);
        pending.find(d => d.id === id).mode = modeAt(mode).id;
        return config === HANDLE ? 0 : 1001;
    },
    CGDisplayCopyDisplayMode: id => pointerTo(modeOf(shown(find(id)))),
    CGDisplayCopyAllDisplayModes(id) { modeList = find(id).modes; return 0x7e0000000000; },
    CFArrayGetCount: () => modeList.length,
    CFArrayGetValueAtIndex: (list, i) => pointerTo(modeList[i]),
    CGDisplayModeGetWidth: p => modeAt(p).w,
    CGDisplayModeGetHeight: p => modeAt(p).h,
    CGDisplayModeGetPixelWidth: p => modeAt(p).w * (modeAt(p).scale || 1),
    CGDisplayModeGetPixelHeight: p => modeAt(p).h * (modeAt(p).scale || 1),
    CGDisplayModeGetRefreshRate: p => modeAt(p).hz,
    CGDisplayModeGetIODisplayModeID: p => modeAt(p).id,
    CGDisplayBounds(id) {
        const d = shown(find(id)), m = modeOf(d);
        return { origin: { x: d.x, y: d.y }, size: { width: m.w, height: m.h } };
    },
    CGDisplayIsMain: id => (shown(find(id)).x === 0 && shown(find(id)).y === 0 && !find(id).mirrors ? 1 : 0),
    CGDisplayIsOnline: id => (find(id) ? 1 : 0),
    CGDisplayIsBuiltin: id => (find(id).builtin ? 1 : 0),
    CGDisplayMirrorsDisplay: id => find(id).mirrors || 0,
    CGDisplayRotation: () => 0,
    CGDisplayVendorNumber: id => find(id).vendor,
    CGDisplayModelNumber: id => find(id).model,
    CGRestorePermanentDisplayConfiguration() {
        record('restore-permanent');
        model.displays = JSON.parse(JSON.stringify(model.permanent));
        fs.writeFileSync(stateFile, JSON.stringify(model));
    }
};

const accepts = {
    'int': Number.isInteger, 'unsigned int': v => Number.isInteger(v) && v >= 0, 'long': Number.isInteger,
    'unsigned long': v => Number.isSafeInteger(v) && v >= 0, 'double': v => typeof v === 'number',
    'void *': v => v instanceof Pointer, 'id': v => typeof v === 'object'
};
const bridge = object => object;
bridge.NSMutableData = { dataWithLength: data };
// What CoreGraphics.bridgesupport provides without any binding.
['CGDisplayBounds', 'CGDisplayIsMain', 'CGDisplayIsOnline', 'CGDisplayIsBuiltin', 'CGDisplayMirrorsDisplay',
    'CGDisplayRotation', 'CGDisplayVendorNumber', 'CGRestorePermanentDisplayConfiguration'
].forEach(name => { bridge[name] = natives[name]; });

const ObjC = {
    import() {},
    unwrap: value => value.js,
    bindFunction(name, [, types]) {
        if (!natives[name]) throw new Error('no such function: ' + name);
        bridge[name] = (...given) => {
            if (given.length !== types.length) throw new Error(`${name}: ${given.length} arguments for ${types.length}`);
            given.forEach((value, i) => {
                if (!accepts[types[i]](value)) throw new Error(`${name}: argument ${i} is not ${types[i]}: ${value}`);
            });
            return failing.includes(name) ? 1000 : natives[name](...given);
        };
    }
};

try {
    const context = vm.createContext({ ObjC, $: bridge });
    vm.runInContext(script, context);
    context.argvFromHost = args;
    process.stdout.write(vm.runInContext('run(argvFromHost)', context) + '\n');
} catch (error) {
    process.stderr.write(`execution error: Error: ${error.message} (-2700)\n`);
    process.exit(1);
}
