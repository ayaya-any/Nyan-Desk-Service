import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, '..');
const WEB_DIR = path.join(ROOT_DIR, 'web');
const WEB_NODE_MODULES = path.join(WEB_DIR, 'node_modules');
const WEB_DIST = path.join(WEB_DIR, 'dist');
const IS_WIN = process.platform === 'win32';
const BIN_NAME = IS_WIN ? 'nyan-desk-service.exe' : 'nyan-desk-service';
const CARGO_OFFLINE = process.env.NYAN_OFFLINE === '1';

const COLORS = {
  reset: '\x1b[0m',
  dim: '\x1b[2m',
  cyan: '\x1b[36m',
  magenta: '\x1b[35m',
  green: '\x1b[32m',
  yellow: '\x1b[33m',
  red: '\x1b[31m',
};

function log(tag, color, msg) {
  process.stdout.write(`${color}[${tag}]${COLORS.reset} ${msg}\n`);
}

function logErr(tag, msg) {
  process.stderr.write(`${COLORS.red}[${tag}]${COLORS.reset} ${msg}\n`);
}

function cargoArgs(args) {
  if (!CARGO_OFFLINE || args.includes('--offline') || args.length === 0) {
    return args;
  }
  return [args[0], '--offline', ...args.slice(1)];
}

function runProcess(cmd, args, opts = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, {
      cwd: opts.cwd ?? ROOT_DIR,
      env: { ...process.env, ...(opts.env ?? {}) },
      stdio: opts.prefix ? ['inherit', 'pipe', 'pipe'] : 'inherit',
      shell: opts.shell ?? false,
    });

    if (opts.prefix) {
      pipePrefixed(child.stdout, opts.prefix, opts.color ?? COLORS.cyan, process.stdout);
      pipePrefixed(child.stderr, opts.prefix, opts.color ?? COLORS.cyan, process.stderr);
    }

    child.on('error', reject);
    child.on('close', (code, signal) => {
      if (code === 0) {
        resolve(0);
      } else {
        const err = new Error(
          `${cmd} ${args.join(' ')} exited with ${signal ? `signal ${signal}` : `code ${code}`}`,
        );
        err.exitCode = code ?? 1;
        reject(err);
      }
    });
  });
}

function pipePrefixed(stream, prefix, color, target) {
  if (!stream) return;
  let buffer = '';
  stream.on('data', (chunk) => {
    buffer += chunk.toString();
    const lines = buffer.split(/\r?\n/);
    buffer = lines.pop() ?? '';
    for (const line of lines) {
      target.write(`${color}[${prefix}]${COLORS.reset} ${line}\n`);
    }
  });
  stream.on('end', () => {
    if (buffer.length > 0) {
      target.write(`${color}[${prefix}]${COLORS.reset} ${buffer}\n`);
      buffer = '';
    }
  });
}

async function ensureWebDeps({ force = false } = {}) {
  const viteBin = path.join(WEB_NODE_MODULES, 'vite', 'bin', 'vite.js');
  if (!force && fs.existsSync(viteBin)) {
    return;
  }
  log('nyan', COLORS.green, '正在安装前端依赖 (web/)...');
  await runProcess('npm', ['--prefix', 'web', 'install'], { shell: IS_WIN });
}

async function runTsc() {
  await ensureWebDeps();
  const tscBin = path.join(WEB_NODE_MODULES, 'typescript', 'bin', 'tsc');
  log('web', COLORS.magenta, '正在执行 TypeScript 类型检查 (tsc -b)...');
  await runProcess(process.execPath, [tscBin, '-b'], { cwd: WEB_DIR });
}

async function buildWeb() {
  await ensureWebDeps();
  const tscBin = path.join(WEB_NODE_MODULES, 'typescript', 'bin', 'tsc');
  const viteBin = path.join(WEB_NODE_MODULES, 'vite', 'bin', 'vite.js');
  log('web', COLORS.magenta, '正在构建 React Material Design 3 管理前端...');
  await runProcess(process.execPath, [tscBin, '-b'], { cwd: WEB_DIR });
  await runProcess(process.execPath, [viteBin, 'build'], { cwd: WEB_DIR });
}

async function ensureWebDist() {
  if (!fs.existsSync(path.join(WEB_DIST, 'index.html'))) {
    log('nyan', COLORS.yellow, '未检测到 web/dist，先构建一次前端静态资源以满足 rust-embed...');
    await buildWeb();
  }
}

function resolveApiTargetFromArgs(extraArgs) {
  let bind = process.env.NYAN_METRICS_BIND || '127.0.0.1:19531';
  for (let i = 0; i < extraArgs.length; i++) {
    const arg = extraArgs[i];
    if (arg === '--metrics-bind' && extraArgs[i + 1]) {
      bind = extraArgs[i + 1];
      break;
    }
    if (arg.startsWith('--metrics-bind=')) {
      bind = arg.slice('--metrics-bind='.length);
      break;
    }
  }
  bind = bind.replace(/^0\.0\.0\.0:/, '127.0.0.1:').replace(/^\[::\]:/, '127.0.0.1:');
  return `http://${bind}`;
}

function killChild(child) {
  return new Promise((resolve) => {
    if (!child || child.exitCode !== null || child.killed) {
      resolve();
      return;
    }
    const timer = setTimeout(() => {
      try {
        if (IS_WIN && child.pid) {
          spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
        } else {
          child.kill('SIGKILL');
        }
      } catch {
        // ignore
      }
      resolve();
    }, 2000);

    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });

    try {
      child.kill('SIGTERM');
    } catch {
      clearTimeout(timer);
      resolve();
    }
  });
}

async function runDevMode({ withVite, extraArgs }) {
  await ensureWebDeps();
  await ensureWebDist();

  const apiTarget = resolveApiTargetFromArgs(extraArgs);
  const debugBin = path.join(ROOT_DIR, 'target', 'debug', BIN_NAME);

  let serverProc = null;
  let viteProc = null;
  let shuttingDown = false;
  let reloading = false;
  let reloadQueued = false;
  const watchers = [];

  async function buildAndStartServer(reason) {
    if (shuttingDown) return;
    if (reloading) {
      reloadQueued = true;
      return;
    }
    reloading = true;
    try {
      if (reason) {
        log('rust', COLORS.cyan, `${reason}，正在重新编译 Rust 服务端...`);
      } else {
        log('rust', COLORS.cyan, '正在编译开发版 Rust 服务端 (cargo build)...');
      }
      await runProcess('cargo', cargoArgs(['build']), {
        prefix: 'rust',
        color: COLORS.cyan,
      });
      if (shuttingDown) return;

      if (serverProc) {
        log('rust', COLORS.cyan, '正在重启 Rust 服务端实例...');
        await killChild(serverProc);
        serverProc = null;
      }

      serverProc = spawn(debugBin, extraArgs, {
        cwd: ROOT_DIR,
        env: process.env,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      pipePrefixed(serverProc.stdout, 'rust', COLORS.cyan, process.stdout);
      pipePrefixed(serverProc.stderr, 'rust', COLORS.cyan, process.stderr);

      serverProc.on('exit', (code, signal) => {
        if (!shuttingDown && !reloading) {
          log(
            'rust',
            COLORS.yellow,
            `服务端已退出 (${signal ? `signal ${signal}` : `code ${code}`})，修改 src/ 文件后将自动重建重启`,
          );
        }
      });
    } catch (err) {
      logErr('rust', `编译失败：${err.message}（修复代码保存后将自动重试）`);
    } finally {
      reloading = false;
      if (reloadQueued && !shuttingDown) {
        reloadQueued = false;
        void buildAndStartServer('检测到新变更');
      }
    }
  }

  async function shutdown(code = 0) {
    if (shuttingDown) return;
    shuttingDown = true;
    log('nyan', COLORS.yellow, '正在优雅关闭开发进程...');
    for (const w of watchers) {
      try {
        w.close();
      } catch {
        // ignore
      }
    }
    await Promise.all([killChild(viteProc), killChild(serverProc)]);
    process.exit(code);
  }

  process.on('SIGINT', () => void shutdown(0));
  process.on('SIGTERM', () => void shutdown(0));

  await buildAndStartServer(null);

  if (withVite) {
    const viteBin = path.join(WEB_NODE_MODULES, 'vite', 'bin', 'vite.js');
    log('nyan', COLORS.green, `启动 Vite React M3 热重载开发服务器 -> 代理后端 ${apiTarget}`);
    viteProc = spawn(process.execPath, [viteBin], {
      cwd: WEB_DIR,
      env: { ...process.env, VITE_API_TARGET: apiTarget },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    pipePrefixed(viteProc.stdout, 'vite', COLORS.magenta, process.stdout);
    pipePrefixed(viteProc.stderr, 'vite', COLORS.magenta, process.stderr);
    viteProc.on('exit', (code) => {
      if (!shuttingDown) {
        logErr('vite', `Vite 开发服务器意外退出 (code=${code})`);
        void shutdown(code ?? 1);
      }
    });
  }

  // Watch Rust sources (src/ + Cargo.toml) for automatic rebuild & restart
  let debounceTimer = null;
  const triggerReload = (file) => {
    if (shuttingDown) return;
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      void buildAndStartServer(`检测到 ${file} 变更`);
    }, 350);
  };

  try {
    const srcWatcher = fs.watch(path.join(ROOT_DIR, 'src'), { recursive: true }, (_ev, filename) => {
      if (filename && filename.endsWith('.rs')) {
        triggerReload(`src/${filename}`);
      }
    });
    watchers.push(srcWatcher);
  } catch {
    // Fallback silently if platform does not support recursive watch
  }

  try {
    const cargoWatcher = fs.watch(path.join(ROOT_DIR, 'Cargo.toml'), () => {
      triggerReload('Cargo.toml');
    });
    watchers.push(cargoWatcher);
  } catch {
    // ignore
  }

  log(
    'nyan',
    COLORS.green,
    withVite
      ? `开发模式已就绪：前端 HMR http://127.0.0.1:5173 ｜ 后端 API ${apiTarget} ｜ 监听 src/ 自动重启`
      : `Rust 开发服务已就绪：${apiTarget} ｜ 监听 src/ 自动重启`,
  );
}

async function main() {
  const [, , command, ...extraArgs] = process.argv;

  switch (command) {
    case 'ensure-web-deps': {
      await ensureWebDeps({ force: false });
      break;
    }

    case 'setup': {
      await ensureWebDeps({ force: true });
      break;
    }

    case 'dev': {
      await runDevMode({ withVite: true, extraArgs });
      break;
    }

    case 'dev:server': {
      await runDevMode({ withVite: false, extraArgs });
      break;
    }

    case 'dev:web': {
      await ensureWebDeps();
      const viteBin = path.join(WEB_NODE_MODULES, 'vite', 'bin', 'vite.js');
      const apiTarget = resolveApiTargetFromArgs(extraArgs);
      log('vite', COLORS.magenta, `启动前端 Vite 开发服务器 (API 代理 -> ${apiTarget})...`);
      await runProcess(process.execPath, [viteBin, ...extraArgs], {
        cwd: WEB_DIR,
        env: { VITE_API_TARGET: apiTarget },
      });
      break;
    }

    case 'build:web': {
      await buildWeb();
      break;
    }

    case 'build:server': {
      await ensureWebDist();
      log('rust', COLORS.cyan, '正在构建 Release 单文件服务端二进制...');
      await runProcess('cargo', cargoArgs(['build', '--release', ...extraArgs]));
      log('nyan', COLORS.green, `Release 构建完成：target/release/${BIN_NAME}`);
      break;
    }

    case 'build': {
      await buildWeb();
      log('rust', COLORS.cyan, '正在嵌入前端资源并构建 Release 单文件服务端二进制...');
      await runProcess('cargo', cargoArgs(['build', '--release', ...extraArgs]));
      log('nyan', COLORS.green, `全量生产构建完成：target/release/${BIN_NAME}`);
      break;
    }

    case 'build:debug': {
      await buildWeb();
      log('rust', COLORS.cyan, '正在构建 Debug 版服务端二进制...');
      await runProcess('cargo', cargoArgs(['build', ...extraArgs]));
      log('nyan', COLORS.green, `Debug 构建完成：target/debug/${BIN_NAME}`);
      break;
    }

    case 'start': {
      const releaseBin = path.join(ROOT_DIR, 'target', 'release', BIN_NAME);
      if (!fs.existsSync(releaseBin)) {
        log('nyan', COLORS.yellow, '未找到 Release 二进制，先执行全量生产构建...');
        await buildWeb();
        await runProcess('cargo', cargoArgs(['build', '--release']));
      }
      log('nyan', COLORS.green, `启动 Nyan-Desk-Service (release)...`);
      await runProcess(releaseBin, extraArgs);
      break;
    }

    case 'test': {
      await runTsc();
      await ensureWebDist();
      log('rust', COLORS.cyan, '正在运行 Rust 集成测试 (cargo test)...');
      await runProcess('cargo', cargoArgs(['test', ...extraArgs]));
      log('nyan', COLORS.green, '全部前端类型检查与 Rust 集成测试已通过！');
      break;
    }

    case 'test:rust': {
      await ensureWebDist();
      await runProcess('cargo', cargoArgs(['test', ...extraArgs]));
      break;
    }

    case 'check': {
      await runTsc();
      await ensureWebDist();
      log('rust', COLORS.cyan, '正在运行 Rust Clippy 静态检查...');
      await runProcess(
        'cargo',
        cargoArgs(['clippy', '--all-targets', ...extraArgs, '--', '-D', 'warnings']),
      );
      log('nyan', COLORS.green, 'TypeScript 与 Clippy 全部检查零警告通过！');
      break;
    }

    case 'clean': {
      log('nyan', COLORS.yellow, '正在清理 web/dist 与 Rust target 构建产物...');
      fs.rmSync(WEB_DIST, { recursive: true, force: true });
      await runProcess('cargo', ['clean']);
      log('nyan', COLORS.green, '清理完成。');
      break;
    }

    default: {
      logErr('nyan', `未知命令: ${command ?? '(空)'}`);
      process.exit(1);
    }
  }
}

main().catch((err) => {
  logErr('nyan', err.message || String(err));
  process.exit(err.exitCode ?? 1);
});
