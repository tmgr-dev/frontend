const REDACTED = '[REDACTED]';

export interface RedactResult {
	text: string;
	redactedCount: number;
}

export interface TruncateResult {
	text: string;
	truncated: boolean;
	omittedChars: number;
}

const SECRET_KEY_RE =
	/(?:^|_)(?:KEY|KEYS|PASS|PGPASS|DBPASS|PWD|AUTH|CRED|CREDS|PASSPHRASE|PASSCODE)$|(?:TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL|BEARER|APIKEY|ACCESSKEY|PRIVATEKEY|AUTHKEY|SIGNINGKEY|AUTHORIZATION)/i;

const PLACEHOLDER_RE =
	/^(?:\$\{?[A-Za-z_][A-Za-z0-9_]*\}?|<[^>\s]{1,64}>|\[REDACTED\]|\*{3,}|x{4,}|true|false|null|none|undefined|\d{1,4})$/i;

const isSecretKeyName = (key: string): boolean => SECRET_KEY_RE.test(key);

const isPlaceholderValue = (val: string): boolean => {
	const trimmed = val.replace(/^["']|["']$/g, '').trim();
	return trimmed.length === 0 || PLACEHOLDER_RE.test(trimmed);
};

export const redactSecrets = (input: string): RedactResult => {
	if (!input) return { text: input, redactedCount: 0 };
	let text = input;
	let redactedCount = 0;

	const replace = (
		pattern: RegExp,
		replacer: (...args: string[]) => string,
	) => {
		text = text.replace(pattern, (...args) => {
			const match = args[0] as string;
			const next = replacer(...(args as string[]));
			if (next !== match) redactedCount += 1;
			return next;
		});
	};

	// 1. Multi-line PEM private key blocks
	replace(
		/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g,
		() => `[REDACTED PRIVATE KEY]`,
	);
	// Truncated/unclosed PEM private key header
	replace(
		/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[^\n]*(?:\n[A-Za-z0-9+/=\s]{16,})*/g,
		() => `[REDACTED PRIVATE KEY]`,
	);

	// 2. Authorization / API key / Cookie HTTP headers
	replace(
		/(\b(?:authorization)\s*:\s*(?:bearer|basic|token)\s+)([^\s'"`,;]+)/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);
	replace(
		/(\b(?:x-[a-z-]*(?:api-?key|token|secret|auth)[a-z-]*|(?:set-)?cookie)\s*:\s*)([^\r\n]+)/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);
	replace(/(\bbearer\s+)([A-Za-z0-9._~+/-]{12,}=*)/gi, (_m, prefix, val) =>
		isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);

	// 3. URLs with embedded credentials: scheme://user:pass@host
	replace(
		/([A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s/:@]*:)([^\s/@]+)(@)/g,
		(_m, prefix, pass, at) =>
			isPlaceholderValue(pass)
				? `${prefix}${pass}${at}`
				: `${prefix}${REDACTED}${at}`,
	);

	// 4. Slack / Discord webhooks
	replace(
		/(https?:\/\/hooks\.slack\.com\/(?:services|workflows|triggers)\/)[^\s'"]+/gi,
		(_m, prefix) => `${prefix}${REDACTED}`,
	);
	replace(
		/(https?:\/\/discord(?:app)?\.com\/api\/(?:v\d+\/)?webhooks\/\d+\/)[^\s'"]+/gi,
		(_m, prefix) => `${prefix}${REDACTED}`,
	);

	// 5. Well-known vendor tokens & JWTs
	replace(
		/\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{16,}|sk-(?:proj-|ant-)?[A-Za-z0-9_-]{16,}|(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{8,}|whsec_[A-Za-z0-9]{16,}|xox[bapsr]-[A-Za-z0-9-]{10,}|xapp-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}|npm_[A-Za-z0-9]{30,}|(?:AKIA|ASIA)[0-9A-Z]{16}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})\b/g,
		() => REDACTED,
	);

	// 6. Query string secret parameters
	replace(
		/([?&](?:token|access_token|id_token|refresh_token|api[_-]?key|secret|client_secret|password|passwd)=)([^&\s#'"]+)/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);

	// 7. CLI password flags: curl -u user:pass, mysql -ppass, redis-cli -a pass
	replace(
		/(\bcurl\b[^\n|;&]*\s(?:-[A-Za-z]*u|--user)(?:=|\s+)[^\s:]+:)([^\s'"]+)/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);
	replace(
		/(\b(?:mysql\w*|redis-cli|sshpass)\b[^\n|;&]*\s-(?:p|a)\s*)([^\s'"]+)/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);
	replace(
		/(--(?:password|passwd|token|api[-_]?key|secret|access[-_]?key|auth[-_]?token)(?:=|\s+))((?:"[^"]*"|'[^']*'|[^\s'"]+))/gi,
		(_m, prefix, val) =>
			isPlaceholderValue(val) ? `${prefix}${val}` : `${prefix}${REDACTED}`,
	);

	// 8. Env / config assignments: KEY=VALUE or "key": "value"
	replace(
		/(^|[\s;&|(,])([A-Za-z_][A-Za-z0-9_]*)=((?:"[^"\n]*"|'[^'\n]*'|[^\s;&|)'"]+))/gm,
		(match, lead, key, val) => {
			if (!isSecretKeyName(key) || isPlaceholderValue(val)) return match;
			return `${lead}${key}=${REDACTED}`;
		},
	);
	replace(
		/(["']([A-Za-z_][A-Za-z0-9_-]*)["']\s*:\s*["'])([^"'\r\n]+)(["'])/g,
		(match, prefix, key, val, suffix) => {
			if (!isSecretKeyName(key) || isPlaceholderValue(val)) return match;
			return `${prefix}${REDACTED}${suffix}`;
		},
	);

	return { text, redactedCount };
};

export const DEFAULT_MAX_OUTPUT_CHARS = 12_000;

export const truncateOutput = (
	text: string,
	maxChars = DEFAULT_MAX_OUTPUT_CHARS,
): TruncateResult => {
	if (maxChars <= 0 || text.length <= maxChars) {
		return { text, truncated: false, omittedChars: 0 };
	}
	const headBudget = Math.floor(maxChars * 0.25);
	const tailBudget = Math.max(0, maxChars - headBudget);
	const head = text.slice(0, headBudget).trimEnd();
	const tail = text.slice(text.length - tailBudget).trimStart();
	const omittedChars = Math.max(0, text.length - head.length - tail.length);
	return {
		text: `${head}\n\n… [${omittedChars} characters truncated] …\n\n${tail}`,
		truncated: true,
		omittedChars,
	};
};
