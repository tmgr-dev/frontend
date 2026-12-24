import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, loadEnv, type Plugin } from 'vite';
import { VitePWA } from 'vite-plugin-pwa';
import { pwaWorkbox } from './pwa/pwaWorkbox';
import { prerenderDocs } from './src/utils/docsPrerender';
import { stripAnalytics } from './src/utils/stripAnalytics';

const appVersion: string =
	process.env.VITE_APP_VERSION ||
	JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8'))
		.version;

const escapeRegExp = (value: string) =>
	value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** One codeSplitting group: every module under node_modules/<pkg>/ for the listed packages. */
const vendorGroup = (name: string, packages: string[], priority: number) => ({
	name,
	priority,
	test: new RegExp(
		`[\\\\/]node_modules[\\\\/](${packages
			.map(escapeRegExp)
			.join('|')})[\\\\/]`,
	),
});

const desktopWithoutAnalytics = (): Plugin => {
	let mode = '';
	return {
		name: 'desktop-without-analytics',
		configResolved(config) {
			mode = config.mode;
		},
		transformIndexHtml: (html) =>
			mode === 'desktop' ? stripAnalytics(html) : html,
	};
};

const docsDir = fileURLToPath(new URL('./src/docs/', import.meta.url));

const docsPrerender = (): Plugin => {
	let mode = '';
	let apiBase: string | undefined;
	return {
		name: 'docs-prerender',
		apply: 'build',
		enforce: 'post',
		configResolved(config) {
			mode = config.mode;
			apiBase = loadEnv(mode, process.cwd(), '').VITE_API_BASE_URL;
		},
		generateBundle(_options, bundle) {
			if (mode === 'desktop') return;
			const index = bundle['index.html'];
			if (index?.type !== 'asset')
				this.error('docs-prerender: index.html is not in the bundle');
			const files = Object.fromEntries(
				readdirSync(docsDir, { recursive: true, encoding: 'utf8' })
					.filter((file) => file.endsWith('.md'))
					.map((file) => [
						`./${file.split('\\').join('/')}`,
						readFileSync(`${docsDir}${file}`, 'utf8'),
					]),
			);
			const docsChunk = Object.values(bundle).find(
				(item) =>
					item.type === 'chunk' &&
					/[\\/]src[\\/]pages[\\/]DocsPage\.vue$/.test(
						item.facadeModuleId ?? '',
					),
			);
			const { pages, sitemap } = prerenderDocs({
				files,
				template: String(index.source),
				apiBase,
				headExtra: docsChunk
					? `<link rel="modulepreload" crossorigin href="/${docsChunk.fileName}">`
					: '',
			});
			for (const page of pages)
				this.emitFile({
					type: 'asset',
					fileName: page.fileName,
					source: page.html,
				});
			this.emitFile({
				type: 'asset',
				fileName: 'sitemap.xml',
				source: sitemap,
			});
		},
	};
};

const standaloneDevPages = [
	'/runner-terminal.html',
	'/terminal.html',
	'/decisions.html',
	'/outbox.html',
	'/decisions-phones.html',
	'/manager.html',
	'/popover.html',
	'/toast.html',
	'/recorder-overlay.html',
	'/system-voice-pill.html',
];

const runnerTerminalDevCsp = (): Plugin => ({
	name: 'runner-terminal-dev-csp',
	apply: 'serve',
	transformIndexHtml: {
		order: 'pre',
		handler: (html, ctx) =>
			standaloneDevPages.includes(ctx.path)
				? html.replace(
						'connect-src ipc: http://ipc.localhost',
						'connect-src ipc: http://ipc.localhost ws://localhost:* ws://127.0.0.1:*',
					)
				: html,
	},
});

export default defineConfig({
	define: { __APP_VERSION__: JSON.stringify(appVersion) },
	plugins: [
		tailwindcss(),
		vue(),
		desktopWithoutAnalytics(),
		runnerTerminalDevCsp(),
		docsPrerender(),
		VitePWA({
			disable: Boolean(process.env.TAURI_ENV_PLATFORM),
			registerType: 'autoUpdate',
			devOptions: {
				enabled: true,
			},
			includeAssets: [
				'favicon.ico',
				'apple-touch-icon.png',
				'safari-pinned-tab.svg',
			],
			manifest: {
				name: 'TMGR - Task Manager',
				short_name: 'TMGR',
				description: 'Task management system with time tracking',
				theme_color: '#555555',
				background_color: '#1a1a1a',
				display: 'standalone',
				id: '/',
				start_url: '/app',
				scope: '/',
				icons: [
					{
						src: 'favicon-32x32.png',
						sizes: '32x32',
						type: 'image/png',
					},
					{
						src: 'apple-touch-icon.png',
						sizes: '180x180',
						type: 'image/png',
					},
					{
						src: 'android-chrome-192x192.png',
						sizes: '192x192',
						type: 'image/png',
					},
					{
						src: 'android-chrome-512x512.png',
						sizes: '512x512',
						type: 'image/png',
						purpose: 'any maskable',
					},
				],
			},
			workbox: pwaWorkbox,
		}),
	],
	resolve: {
		alias: [
			{
				find: '@',
				replacement: fileURLToPath(new URL('./src', import.meta.url)),
			},
		],
	},
	css: {
		preprocessorOptions: {
			scss: {
				quietDeps: true,
				logger: {
					warn: () => {},
				},
				silenceDeprecations: ['legacy-js-api'],
			},
		},
	},
	server: {
		watch: {
			ignored: ['**/src-tauri/**'],
		},
	},
	build: {
		target: 'es2020',
		minify: 'terser',
		terserOptions: {
			compress: {
				drop_console: true,
				drop_debugger: true,
				pure_funcs: ['console.log', 'console.info', 'console.debug'],
			},
		},
		rolldownOptions: {
			input: {
				main: fileURLToPath(new URL('./index.html', import.meta.url)),
				'runner-terminal': fileURLToPath(
					new URL('./runner-terminal.html', import.meta.url),
				),
				terminal: fileURLToPath(new URL('./terminal.html', import.meta.url)),
				decisions: fileURLToPath(new URL('./decisions.html', import.meta.url)),
				outbox: fileURLToPath(new URL('./outbox.html', import.meta.url)),
				manager: fileURLToPath(new URL('./manager.html', import.meta.url)),
				'decisions-phones': fileURLToPath(
					new URL('./decisions-phones.html', import.meta.url),
				),
				popover: fileURLToPath(new URL('./popover.html', import.meta.url)),
				toast: fileURLToPath(new URL('./toast.html', import.meta.url)),
				'recorder-overlay': fileURLToPath(
					new URL('./recorder-overlay.html', import.meta.url),
				),
				'system-voice-pill': fileURLToPath(
					new URL('./system-voice-pill.html', import.meta.url),
				),
			},
			output: {
				// Vite 8 builds with rolldown: the object form of manualChunks is gone and the
				// function form is deprecated, so the same package -> chunk map is expressed as
				// codeSplitting groups. Higher priority wins when a module matches several.
				codeSplitting: {
					groups: [
						// Virtual runtime helpers (id starts with \0, e.g. \0vite/preload-helper.js,
						// \0@oxc-project+runtime@.../helpers/esm/defineProperty.js) are shared by
						// every group below via includeDependenciesRecursively. Without this group,
						// whichever vendor group first pulls one in (e.g. vendor-markdown) absorbs it,
						// forcing the entry chunk to statically import that whole vendor chunk just to
						// reach the helper. Highest priority so these always land in their own tiny
						// chunk instead.
						{
							name: 'runtime-helpers',
							priority: 100,
							test: /^\0/,
						},
						{
							name: (id: string) => {
								const lang = /[\\/]src[\\/]locales[\\/]([^\\/]+)[\\/]/.exec(
									id,
								)?.[1];
								return lang ? `locale-${lang}` : null;
							},
							priority: 90,
							test: /[\\/]src[\\/]locales[\\/](?!en[\\/])/,
						},
						vendorGroup(
							'vendor-vue',
							[
								'vue',
								'vue-router',
								'vuex',
								'vue-i18n',
								'@intlify/core-base',
								'@intlify/message-compiler',
								'@intlify/shared',
							],
							60,
						),
						vendorGroup(
							'vendor-editor',
							[
								'@editorjs/editorjs',
								'@editorjs/header',
								'@editorjs/list',
								'@editorjs/delimiter',
								'@editorjs/embed',
								'@editorjs/inline-code',
								'@editorjs/link',
								'@editorjs/marker',
								'@editorjs/quote',
								'@editorjs/raw',
								'@editorjs/table',
								'@editorjs/warning',
								'@bomdi/codebox',
								'editorjs-drag-drop',
							],
							50,
						),
						vendorGroup(
							'vendor-ui',
							[
								'@headlessui/vue',
								'radix-vue',
								'@vueuse/core',
								'lucide-vue-next',
								'@radial-color-picker/vue-color-picker',
							],
							40,
						),
						vendorGroup(
							'vendor-utils',
							['axios', 'date-fns', 'canvas-confetti', 'vuedraggable'],
							30,
						),
						vendorGroup('vendor-markdown', ['md-editor-v3'], 20),
						vendorGroup('vendor-highlight', ['highlight.js'], 20),
						vendorGroup(
							'vendor-graph',
							['d3-force', 'd3-quadtree', 'd3-dispatch', 'd3-timer'],
							15,
						),
						vendorGroup('vendor-pusher', ['pusher-js', 'laravel-echo'], 10),
					],
				},
				chunkFileNames: 'assets/js/[name]-[hash].js',
				entryFileNames: 'assets/js/[name]-[hash].js',
				assetFileNames: 'assets/[ext]/[name]-[hash].[ext]',
			},
		},
		chunkSizeWarningLimit: 500,
		cssCodeSplit: true,
		sourcemap: false,
		assetsInlineLimit: 4096,
	},
	optimizeDeps: {
		include: ['vue', 'vue-router', 'vuex', 'axios', '@vueuse/core'],
	},
});
