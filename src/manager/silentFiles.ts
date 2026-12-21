const LINE_SUFFIX = /(?::\d+(?::\d+)?|#L\d+(?:-L\d+)?)$/;

const KNOWN_FILENAMES = new Set([
	'Dockerfile',
	'Makefile',
	'Justfile',
	'Procfile',
	'Gemfile',
	'Rakefile',
	'Cargo.toml',
	'Cargo.lock',
	'package.json',
	'tsconfig.json',
	'README.md',
	'LICENSE',
	'.gitignore',
	'.env',
	'.env.local',
	'.env.example',
]);

const RELATIVE_FILE_EXT =
	/\.(?:ts|tsx|js|jsx|mjs|cjs|vue|svelte|rs|py|go|java|kt|rb|php|c|cc|cpp|h|hpp|cs|swift|sh|bash|zsh|json|jsonc|yaml|yml|toml|ini|cfg|conf|env|md|mdx|txt|css|scss|less|html|htm|xml|svg|sql|graphql|proto|tf|hcl|lock|log|csv|diff|patch)$/i;

const normalizeSlashes = (p: string): string => p.replace(/\\/g, '/');

const trimTrailingSlash = (p: string): string => {
	const norm = normalizeSlashes(p);
	return norm.length > 1 ? norm.replace(/\/+$/, '') : norm;
};

export const stripLineSuffix = (raw: string): string =>
	raw.trim().replace(LINE_SUFFIX, '');

export const isPathWithinCwd = (rawPath: string, cwd: string): boolean => {
	const base = trimTrailingSlash(cwd.trim());
	if (!base) return false;
	const target = normalizeSlashes(stripLineSuffix(rawPath));
	if (!target) return false;
	if (target === base) return false;
	return target.startsWith(`${base}/`);
};

export const isPlausibleRelativeFilePath = (raw: string): boolean => {
	const cleaned = stripLineSuffix(raw).replace(/^\.\//, '');
	if (!cleaned || cleaned.length > 260) return false;
	if (/[\s"'`<>|*?\\]/.test(cleaned)) return false;
	if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(cleaned)) return false;
	if (cleaned.startsWith('/') || cleaned.startsWith('~')) return false;
	const segments = cleaned.split('/');
	if (segments.some((s) => !s || s === '.' || s === '..')) return false;
	const leaf = segments[segments.length - 1];
	if (KNOWN_FILENAMES.has(leaf)) return true;
	if (segments.length >= 2 && RELATIVE_FILE_EXT.test(leaf)) return true;
	return RELATIVE_FILE_EXT.test(leaf);
};

export const extractClickableFilePath = (
	target: Element,
	roomCwd?: string,
): string | null => {
	const cwd = roomCwd?.trim();
	if (!cwd) return null;
	if (target.closest('.open-in-btn, .link-copy-btn, .blk-tools')) return null;

	const openPathEl = target.closest<HTMLElement>('.open-path[data-open-path]');
	if (openPathEl) {
		const value = stripLineSuffix(openPathEl.dataset.openPath ?? '');
		return isPathWithinCwd(value, cwd) ? value : null;
	}

	const fileAnchor = target.closest<HTMLAnchorElement>('a[href^="file://"]');
	if (fileAnchor) {
		try {
			const parsed = new URL(fileAnchor.getAttribute('href') ?? '');
			const pathname = decodeURIComponent(parsed.pathname);
			return isPathWithinCwd(pathname, cwd) ? pathname : null;
		} catch {
			return null;
		}
	}

	const codeEl = target.closest<HTMLElement>('code');
	if (codeEl && !codeEl.closest('pre, a')) {
		const raw = (codeEl.textContent ?? '').trim();
		const cleaned = stripLineSuffix(raw);
		if (!cleaned) return null;
		if (isPathWithinCwd(cleaned, cwd)) return cleaned;
		if (isPlausibleRelativeFilePath(cleaned)) {
			return cleaned.replace(/^\.\//, '');
		}
	}

	return null;
};

export const isConflictError = (err: unknown): boolean => {
	const msg = err instanceof Error ? err.message : String(err ?? '');
	return msg.trim().toLowerCase().startsWith('conflict:');
};

export const formatFileSize = (bytes: number): string => {
	if (bytes < 1024) return `${bytes} B`;
	if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
	return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
};
