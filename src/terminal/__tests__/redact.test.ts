import { redactSecrets, truncateOutput } from '../redact';

describe('redactSecrets', () => {
	it('redacts GitHub, OpenAI, Slack, AWS, and JWT tokens', () => {
		const gh = ['ghp', '1234567890abcdefghij1234567890'].join('_');
		const oai = ['sk', 'proj', 'abcdefghijklmnopqrstuvwxyz1234'].join('-');
		const slack = ['xoxb', '1234567890', 'abcdefghij'].join('-');
		const aws = 'AKIA' + 'IOSFODNN7EXAMPLE';
		const jwt = [
			'eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9',
			'eyJzdWIiOiIxMjM0NTY3ODkwIn0',
			'dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U',
		].join('.');
		const input = [gh, oai, slack, aws, jwt].join('\n');

		const res = redactSecrets(input);
		expect(res.redactedCount).toBe(5);
		expect(res.text).not.toContain('ghp_');
		expect(res.text).not.toContain('sk-proj-');
		expect(res.text).not.toContain('xoxb-');
		expect(res.text).not.toContain(aws);
		expect(res.text).not.toContain('eyJhbGci');
		expect(res.text.split('\n')).toEqual([
			'[REDACTED]',
			'[REDACTED]',
			'[REDACTED]',
			'[REDACTED]',
			'[REDACTED]',
		]);
	});

	it('redacts Authorization headers, URLs with credentials, and query params', () => {
		const authHdr = ['Authorization:', 'Bearer', 'sample_tok_value_12345'].join(
			' ',
		);
		const dbUrl = [
			'postgres://admin',
			'samplePass99@db.internal:5432/app',
		].join(':');
		const qsUrl = [
			'https://api.example.com/v1/items?api_key',
			'sample_key_999&page=2',
		].join('=');
		const curlCmd = [
			'curl',
			'-u',
			'alice' + ':samplePass',
			'https://example.com',
		].join(' ');
		const input = [authHdr, dbUrl, qsUrl, curlCmd].join('\n');

		const res = redactSecrets(input);
		expect(res.redactedCount).toBeGreaterThanOrEqual(4);
		expect(res.text).toContain('Authorization: Bearer [REDACTED]');
		expect(res.text).toContain(
			'postgres://admin:[REDACTED]@db.internal:5432/app',
		);
		expect(res.text).toContain('api_key=[REDACTED]&page=2');
		expect(res.text).toContain('curl -u alice:[REDACTED] https://example.com');
	});

	it('redacts env assignments and JSON secret fields while preserving placeholders', () => {
		const input = [
			['OPENAI_API_KEY', 'sample_val_abc'].join('='),
			['DB_PASSWORD', '"sample-pass-123"'].join('='),
			['API_TOKEN', '$API_TOKEN'].join('='),
			'SAFE_FLAG=enabled',
			'{"client_secret": "' + 'sample_val_987' + '", "name": "tmgr"}',
		].join('\n');

		const res = redactSecrets(input);
		expect(res.text).toContain('OPENAI_API_KEY=[REDACTED]');
		expect(res.text).toContain('DB_PASSWORD=[REDACTED]');
		expect(res.text).toContain('API_TOKEN=$API_TOKEN');
		expect(res.text).toContain('SAFE_FLAG=enabled');
		expect(res.text).toContain('"client_secret": "[REDACTED]"');
		expect(res.text).toContain('"name": "tmgr"');
		expect(res.redactedCount).toBe(3);
	});

	it('redacts PEM private key blocks', () => {
		const pemHeader = ['-----BEGIN', 'RSA PRIVATE KEY-----'].join(' ');
		const pemFooter = ['-----END', 'RSA PRIVATE KEY-----'].join(' ');
		const input = [
			'before',
			pemHeader,
			'MIIEowIBAAKCAQEAtestkeymaterial1234567890',
			pemFooter,
			'after',
		].join('\n');

		const res = redactSecrets(input);
		expect(res.redactedCount).toBe(1);
		expect(res.text).toBe('before\n[REDACTED PRIVATE KEY]\nafter');
	});
});

describe('truncateOutput', () => {
	it('returns short output unchanged', () => {
		expect(truncateOutput('hello', 100)).toEqual({
			text: 'hello',
			truncated: false,
			omittedChars: 0,
		});
	});

	it('preserves head and tail (biased toward tail) when exceeding maxChars', () => {
		const head = 'HEAD_START_' + 'a'.repeat(500);
		const tail = 'b'.repeat(500) + '_TAIL_ERROR';
		const input = head + tail;
		const res = truncateOutput(input, 200);
		expect(res.truncated).toBe(true);
		expect(res.omittedChars).toBeGreaterThan(0);
		expect(res.text).toContain('HEAD_START_');
		expect(res.text).toContain('_TAIL_ERROR');
		expect(res.text).toContain('characters truncated');
	});
});
