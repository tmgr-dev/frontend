const WORD_BOUNDARY_LEFT = '(^|[\\s(\\[{"\'«,:;!?-])';
const WORD_BOUNDARY_RIGHT = '(?=$|[\\s)\\]}"\'»,:;!?.-])';

const RULES: Array<[RegExp, string]> = [
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:пулл?\\s+реквест|пулреквест)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1PR',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:мердж\\s+реквест|мерж\\s+реквест)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1MR',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:ворк\\s*три|ворктри)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1worktree',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:ребейз|рибейз)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1rebase',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:гитхаб|гит\\s+хаб)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1GitHub',
	],
	[
		new RegExp(`${WORD_BOUNDARY_LEFT}гит${WORD_BOUNDARY_RIGHT}`, 'giu'),
		'$1git',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:кодекс|кодэкс)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1codex',
	],
	[
		new RegExp(`${WORD_BOUNDARY_LEFT}клод${WORD_BOUNDARY_RIGHT}`, 'giu'),
		'$1claude',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:опенкод|опен\\s+код)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1opencode',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:антигравити|аги|эджи)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1agy',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:тмгр|тиэмджиар)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1tmgr',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:тайпскрипт|тайп\\s+скрипт)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1TypeScript',
	],
	[
		new RegExp(`${WORD_BOUNDARY_LEFT}таури${WORD_BOUNDARY_RIGHT}`, 'giu'),
		'$1Tauri',
	],
	[
		new RegExp(`${WORD_BOUNDARY_LEFT}докер${WORD_BOUNDARY_RIGHT}`, 'giu'),
		'$1Docker',
	],
	[
		new RegExp(
			`${WORD_BOUNDARY_LEFT}(?:кубернетес|кубер)${WORD_BOUNDARY_RIGHT}`,
			'giu',
		),
		'$1Kubernetes',
	],
];

export const normalizeTechTerms = (text: string): string => {
	let out = text;
	for (const [pattern, replacement] of RULES) {
		out = out.replace(pattern, replacement);
	}
	return out;
};
