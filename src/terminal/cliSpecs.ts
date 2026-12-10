import { fuzzyMatch } from './fuzzy';

export interface CliOptionSpec {
	names: readonly string[];
	description: string;
	takesValue?: boolean;
	values?: readonly string[];
	repeatable?: boolean;
}

export interface CliSubcommandSpec {
	name: string;
	aliases?: readonly string[];
	description: string;
	options?: readonly CliOptionSpec[];
	subcommands?: readonly CliSubcommandSpec[];
	args?: readonly { name: string; description: string }[];
}

export interface CliCommandSpec {
	name: string;
	description: string;
	options?: readonly CliOptionSpec[];
	subcommands?: readonly CliSubcommandSpec[];
	args?: readonly { name: string; description: string }[];
}

export interface SpecCandidate {
	insertText: string;
	displayText: string;
	description: string;
	kind: 'command' | 'subcommand' | 'option' | 'arg';
	score: number;
}

const opt = (
	names: string | readonly string[],
	description: string,
	extra?: Partial<Omit<CliOptionSpec, 'names' | 'description'>>,
): CliOptionSpec => ({
	names: typeof names === 'string' ? [names] : names,
	description,
	...extra,
});

const sub = (
	name: string,
	description: string,
	extra?: Partial<Omit<CliSubcommandSpec, 'name' | 'description'>>,
): CliSubcommandSpec => ({
	name,
	description,
	...extra,
});

const K8S_RESOURCES = [
	{ name: 'pods', description: 'Running and completed pods' },
	{ name: 'deployments', description: 'Deployment controllers' },
	{ name: 'services', description: 'Network services' },
	{ name: 'nodes', description: 'Cluster nodes' },
	{ name: 'ingresses', description: 'HTTP/HTTPS ingress routes' },
	{ name: 'configmaps', description: 'Configuration maps' },
	{ name: 'secrets', description: 'Kubernetes secrets' },
	{ name: 'namespaces', description: 'Cluster namespaces' },
	{ name: 'events', description: 'Cluster events' },
	{ name: 'jobs', description: 'Batch jobs' },
	{ name: 'cronjobs', description: 'Scheduled cron jobs' },
	{ name: 'statefulsets', description: 'Stateful workloads' },
	{ name: 'pvc', description: 'Persistent volume claims' },
	{ name: 'all', description: 'All standard resources' },
] as const;

export const CLI_SPECS: readonly CliCommandSpec[] = [
	{
		name: 'git',
		description: 'Distributed version control system',
		options: [
			opt(['-C'], 'Run as if git was started in path', { takesValue: true }),
			opt(['--no-pager'], 'Do not pipe git output into a pager'),
			opt(['--version'], 'Show git version'),
		],
		subcommands: [
			sub('status', 'Show the working tree status', {
				options: [
					opt(['-s', '--short'], 'Give the output in the short-format'),
					opt(['-b', '--branch'], 'Show branch and tracking info'),
					opt(['--porcelain'], 'Machine-readable output'),
					opt(['-u', '--untracked-files'], 'Show untracked files'),
				],
			}),
			sub('add', 'Add file contents to the staging index', {
				options: [
					opt(['-A', '--all'], 'Stage all modified, new, and deleted files'),
					opt(['-p', '--patch'], 'Interactively choose hunks to stage'),
					opt(['-u', '--update'], 'Stage modified and deleted tracked files'),
					opt(['-n', '--dry-run'], 'Show what would be staged without adding'),
				],
			}),
			sub('commit', 'Record changes to the repository', {
				options: [
					opt(
						['-m', '--message'],
						'Use the given message as the commit message',
						{
							takesValue: true,
						},
					),
					opt(['--amend'], 'Amend the previous commit'),
					opt(['--no-edit'], 'Use the selected commit message without editor'),
					opt(['-a', '--all'], 'Automatically stage modified tracked files'),
					opt(['--no-verify'], 'Bypass pre-commit and commit-msg hooks'),
					opt(['--fixup'], 'Construct a commit for autosquash rebase', {
						takesValue: true,
					}),
				],
			}),
			sub('checkout', 'Switch branches or restore working tree files', {
				options: [
					opt(['-b'], 'Create and switch to a new branch', {
						takesValue: true,
					}),
					opt(['-B'], 'Create or reset and switch to a branch', {
						takesValue: true,
					}),
					opt(['--track'], 'Set up upstream tracking configuration'),
				],
			}),
			sub('switch', 'Switch branches cleanly', {
				options: [
					opt(['-c', '--create'], 'Create and switch to a new branch', {
						takesValue: true,
					}),
					opt(
						['-C', '--force-create'],
						'Create or reset and switch to branch',
						{
							takesValue: true,
						},
					),
					opt(['-d', '--detach'], 'Switch to a commit in detached HEAD state'),
				],
			}),
			sub('branch', 'List, create, or delete branches', {
				options: [
					opt(['-a', '--all'], 'List both remote-tracking and local branches'),
					opt(['-r', '--remotes'], 'List remote-tracking branches'),
					opt(['-d', '--delete'], 'Delete a merged branch', {
						takesValue: true,
					}),
					opt(['-D'], 'Force delete a branch', { takesValue: true }),
					opt(['-m', '--move'], 'Rename a branch', { takesValue: true }),
					opt(['-vv'], 'Show SHA-1, commit subject, and upstream'),
				],
			}),
			sub('diff', 'Show changes between commits, working tree, etc.', {
				options: [
					opt(['--staged', '--cached'], 'Show staged changes'),
					opt(['--stat'], 'Generate a diffstat summary'),
					opt(['--name-only'], 'Show only names of changed files'),
					opt(['--name-status'], 'Show names and status of changed files'),
					opt(['-w', '--ignore-all-space'], 'Ignore whitespace differences'),
				],
			}),
			sub('log', 'Show commit logs', {
				options: [
					opt(['--oneline'], 'Condense each commit to a single line'),
					opt(['--graph'], 'Draw a text-based graphical commit history'),
					opt(['--all'], 'Show all refs (branches, tags, remotes)'),
					opt(['--stat'], 'Include diffstat for each commit'),
					opt(['-n'], 'Limit the number of commits to output', {
						takesValue: true,
					}),
					opt(['-p', '--patch'], 'Show patch for each commit'),
				],
			}),
			sub('pull', 'Fetch from and integrate with another repository', {
				options: [
					opt(['--rebase'], 'Rebase current branch on top of upstream'),
					opt(['--ff-only'], 'Refuse to merge unless fast-forward is possible'),
					opt(['--autostash'], 'Automatically stash/unstash local changes'),
				],
			}),
			sub('push', 'Update remote refs along with associated objects', {
				options: [
					opt(['-u', '--set-upstream'], 'Set upstream tracking for the branch'),
					opt(
						['--force-with-lease'],
						'Force push only if remote matches expected',
					),
					opt(['--tags'], 'Push all tags to remote'),
					opt(['--delete'], 'Delete remote branch or tag', {
						takesValue: true,
					}),
					opt(
						['-n', '--dry-run'],
						'Do everything except actually send updates',
					),
				],
			}),
			sub('fetch', 'Download objects and refs from another repository', {
				options: [
					opt(['--all'], 'Fetch all remotes'),
					opt(['--prune', '-p'], 'Remove deleted remote-tracking references'),
					opt(['--tags'], 'Fetch all tags from the remote'),
				],
			}),
			sub('rebase', 'Reapply commits on top of another base tip', {
				options: [
					opt(['-i', '--interactive'], 'Interactively edit list of commits'),
					opt(['--continue'], 'Continue rebase after resolving conflicts'),
					opt(['--abort'], 'Abort rebase and restore original branch'),
					opt(['--skip'], 'Skip current patch and continue'),
					opt(['--onto'], 'Starting point for new commits', {
						takesValue: true,
					}),
				],
			}),
			sub('merge', 'Join two or more development histories together', {
				options: [
					opt(['--ff-only'], 'Only allow fast-forward merge'),
					opt(['--no-ff'], 'Always create a merge commit'),
					opt(['--squash'], 'Squash all commits into staged changes'),
					opt(['--abort'], 'Abort in-progress merge'),
				],
			}),
			sub('reset', 'Reset current HEAD to the specified state', {
				options: [
					opt(['--soft'], 'Keep index and working tree unchanged'),
					opt(['--mixed'], 'Reset index but keep working tree (default)'),
					opt(['--hard'], 'Reset index and working tree (discards changes)'),
				],
			}),
			sub('restore', 'Restore working tree or staged files', {
				options: [
					opt(['--staged', '-S'], 'Unstage files in the index'),
					opt(['--worktree', '-W'], 'Restore working tree files'),
					opt(['--source'], 'Restore content from a specific commit', {
						takesValue: true,
					}),
				],
			}),
			sub('stash', 'Stash changes in a dirty working directory', {
				subcommands: [
					sub('push', 'Save local modifications to a new stash', {
						options: [
							opt(['-m', '--message'], 'Stash description message', {
								takesValue: true,
							}),
							opt(['-u', '--include-untracked'], 'Include untracked files'),
						],
					}),
					sub('pop', 'Apply and remove the latest stash'),
					sub('apply', 'Apply a stash without removing it'),
					sub('list', 'List all stash entries'),
					sub('drop', 'Remove a single stash entry'),
					sub('show', 'Show changes recorded in stash', {
						options: [opt(['-p'], 'Show diff patch')],
					}),
				],
			}),
			sub('cherry-pick', 'Apply changes introduced by existing commits', {
				options: [
					opt(['--continue'], 'Continue cherry-pick after resolving conflicts'),
					opt(['--abort'], 'Cancel cherry-pick operation'),
					opt(['-n', '--no-commit'], 'Apply changes without committing'),
				],
			}),
			sub('worktree', 'Manage multiple working trees', {
				subcommands: [
					sub('list', 'List details of each worktree'),
					sub('add', 'Create a new working tree', {
						options: [
							opt(['-b'], 'Create a new branch for the worktree', {
								takesValue: true,
							}),
						],
					}),
					sub('remove', 'Remove a working tree', {
						options: [opt(['--force'], 'Force removal even if dirty')],
					}),
					sub('prune', 'Prune stale worktree administrative files'),
				],
			}),
			sub('tag', 'Create, list, delete, or verify tags', {
				options: [
					opt(['-a'], 'Create an annotated tag', { takesValue: true }),
					opt(['-m'], 'Tag message', { takesValue: true }),
					opt(['-l', '--list'], 'List tags matching pattern'),
					opt(['-d'], 'Delete existing tag', { takesValue: true }),
				],
			}),
		],
	},
	{
		name: 'docker',
		description: 'Container runtime and image toolkit',
		subcommands: [
			sub('ps', 'List containers', {
				options: [
					opt(['-a', '--all'], 'Show all containers (default shows running)'),
					opt(['-q', '--quiet'], 'Only display container IDs'),
					opt(['--format'], 'Format output using a Go template', {
						takesValue: true,
					}),
				],
			}),
			sub('images', 'List local images', {
				options: [
					opt(['-a', '--all'], 'Show all images including intermediate'),
					opt(['-q', '--quiet'], 'Only show image IDs'),
				],
			}),
			sub('run', 'Create and run a new container from an image', {
				options: [
					opt(['-d', '--detach'], 'Run container in background'),
					opt(['-it'], 'Interactive terminal session'),
					opt(['--rm'], 'Automatically remove container on exit'),
					opt(['-p', '--publish'], 'Publish container port to host', {
						takesValue: true,
						repeatable: true,
					}),
					opt(['-v', '--volume'], 'Bind mount a volume', {
						takesValue: true,
						repeatable: true,
					}),
					opt(['-e', '--env'], 'Set environment variable', {
						takesValue: true,
						repeatable: true,
					}),
					opt(['--name'], 'Assign a name to the container', {
						takesValue: true,
					}),
				],
			}),
			sub('exec', 'Execute a command in a running container', {
				options: [
					opt(['-it'], 'Interactive terminal session'),
					opt(['-u', '--user'], 'Username or UID', { takesValue: true }),
					opt(['-w', '--workdir'], 'Working directory inside container', {
						takesValue: true,
					}),
				],
			}),
			sub('logs', 'Fetch the logs of a container', {
				options: [
					opt(['-f', '--follow'], 'Follow log output'),
					opt(['--tail'], 'Number of lines to show from the end', {
						takesValue: true,
					}),
					opt(['-t', '--timestamps'], 'Show timestamps'),
					opt(['--since'], 'Show logs since timestamp (e.g. 10m)', {
						takesValue: true,
					}),
				],
			}),
			sub('build', 'Build an image from a Dockerfile', {
				options: [
					opt(['-t', '--tag'], 'Name and optionally tag the image', {
						takesValue: true,
					}),
					opt(['-f', '--file'], 'Name of the Dockerfile', { takesValue: true }),
					opt(['--no-cache'], 'Do not use cache when building'),
					opt(['--platform'], 'Set target platform (e.g. linux/amd64)', {
						takesValue: true,
					}),
				],
			}),
			sub('compose', 'Define and run multi-container applications', {
				subcommands: [
					sub('up', 'Create and start containers', {
						options: [
							opt(['-d', '--detach'], 'Detached mode: run in background'),
							opt(['--build'], 'Build images before starting containers'),
							opt(
								['--force-recreate'],
								'Recreate containers even if unchanged',
							),
						],
					}),
					sub('down', 'Stop and remove containers and networks', {
						options: [
							opt(['-v', '--volumes'], 'Remove named volumes'),
							opt(['--remove-orphans'], 'Remove orphan containers'),
						],
					}),
					sub('logs', 'View output from containers', {
						options: [
							opt(['-f', '--follow'], 'Follow log output'),
							opt(['--tail'], 'Lines to show from end', { takesValue: true }),
						],
					}),
					sub('ps', 'List compose containers'),
					sub('exec', 'Execute a command in a running service container'),
					sub('restart', 'Restart service containers'),
					sub('build', 'Build or rebuild services'),
				],
			}),
			sub('stop', 'Stop one or more running containers'),
			sub('rm', 'Remove one or more containers', {
				options: [opt(['-f', '--force'], 'Force removal of running container')],
			}),
			sub('rmi', 'Remove one or more images'),
			sub('pull', 'Download an image from a registry'),
			sub('push', 'Upload an image to a registry'),
			sub('system', 'Manage Docker resources', {
				subcommands: [
					sub('df', 'Show docker disk usage'),
					sub('prune', 'Remove unused data', {
						options: [
							opt(['-a', '--all'], 'Remove all unused images'),
							opt(['-f', '--force'], 'Do not prompt for confirmation'),
						],
					}),
				],
			}),
		],
	},
	{
		name: 'kubectl',
		description: 'Kubernetes cluster control CLI',
		options: [
			opt(['-n', '--namespace'], 'Kubernetes namespace scope', {
				takesValue: true,
			}),
			opt(['-A', '--all-namespaces'], 'List resources across all namespaces'),
			opt(['--context'], 'Kubeconfig context to use', { takesValue: true }),
			opt(['--kubeconfig'], 'Path to kubeconfig file', { takesValue: true }),
		],
		subcommands: [
			sub('get', 'Display one or many resources', {
				args: K8S_RESOURCES,
				options: [
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
					opt(['-A', '--all-namespaces'], 'Across all namespaces'),
					opt(['-o', '--output'], 'Output format (wide, yaml, json)', {
						takesValue: true,
						values: ['wide', 'yaml', 'json', 'name'],
					}),
					opt(['-w', '--watch'], 'Watch for changes'),
					opt(['-l', '--selector'], 'Label selector filter', {
						takesValue: true,
					}),
				],
			}),
			sub('describe', 'Show detailed state of a resource', {
				args: K8S_RESOURCES,
				options: [
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
				],
			}),
			sub('logs', 'Print the logs for a container in a pod', {
				options: [
					opt(['-f', '--follow'], 'Stream logs'),
					opt(['--tail'], 'Lines of recent log file to display', {
						takesValue: true,
					}),
					opt(['-p', '--previous'], 'Logs from previous terminated container'),
					opt(['-c', '--container'], 'Specify container name', {
						takesValue: true,
					}),
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
				],
			}),
			sub('exec', 'Execute a command in a container', {
				options: [
					opt(['-it'], 'Interactive terminal session'),
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
					opt(['-c', '--container'], 'Container name', { takesValue: true }),
				],
			}),
			sub('apply', 'Apply a configuration to a resource by file', {
				options: [
					opt(['-f', '--filename'], 'YAML/JSON manifest file or directory', {
						takesValue: true,
					}),
					opt(['-k', '--kustomize'], 'Kustomize directory', {
						takesValue: true,
					}),
					opt(['--dry-run'], 'Preview without persisting (client or server)', {
						takesValue: true,
						values: ['client', 'server'],
					}),
				],
			}),
			sub('delete', 'Delete resources by file, name, or selector', {
				args: K8S_RESOURCES,
				options: [
					opt(['-f', '--filename'], 'Manifest file', { takesValue: true }),
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
					opt(['--force'], 'Immediate deletion'),
				],
			}),
			sub('rollout', 'Manage the rollout of a resource', {
				subcommands: [
					sub('status', 'Show the status of a rollout'),
					sub('restart', 'Restart a deployment/daemonset/statefulset'),
					sub('history', 'View previous rollout revisions'),
					sub('undo', 'Undo a previous rollout'),
				],
			}),
			sub('port-forward', 'Forward local ports to a pod or service', {
				options: [
					opt(['-n', '--namespace'], 'Namespace scope', { takesValue: true }),
				],
			}),
			sub('top', 'Display CPU/memory resource usage', {
				subcommands: [
					sub('pods', 'Display resource usage of pods'),
					sub('nodes', 'Display resource usage of nodes'),
				],
			}),
			sub('config', 'Modify kubeconfig files', {
				subcommands: [
					sub('get-contexts', 'List available kubeconfig contexts'),
					sub('current-context', 'Display the current context'),
					sub('use-context', 'Set the current context'),
				],
			}),
		],
	},
	{
		name: 'gh',
		description: 'GitHub CLI',
		subcommands: [
			sub('pr', 'Manage pull requests', {
				subcommands: [
					sub('list', 'List pull requests in a repository', {
						options: [
							opt(['--state'], 'Filter by state', {
								takesValue: true,
								values: ['open', 'closed', 'merged', 'all'],
							}),
							opt(['--author'], 'Filter by author', { takesValue: true }),
						],
					}),
					sub('view', 'View a pull request', {
						options: [opt(['--web', '-w'], 'Open in web browser')],
					}),
					sub('create', 'Create a pull request', {
						options: [
							opt(['--title', '-t'], 'Title for the pull request', {
								takesValue: true,
							}),
							opt(['--body', '-b'], 'Body for the pull request', {
								takesValue: true,
							}),
							opt(['--fill'], 'Use commit info for title and body'),
							opt(['--draft', '-d'], 'Mark pull request as draft'),
							opt(['--base', '-B'], 'Base branch', { takesValue: true }),
						],
					}),
					sub('checks', 'Show CI status for a pull request', {
						options: [opt(['--watch'], 'Watch checks until they finish')],
					}),
					sub('checkout', 'Check out a pull request locally'),
					sub('diff', 'View changes in a pull request'),
					sub('status', 'Show status of relevant pull requests'),
				],
			}),
			sub('issue', 'Manage issues', {
				subcommands: [
					sub('list', 'List issues in a repository'),
					sub('view', 'View an issue'),
					sub('create', 'Create a new issue'),
					sub('close', 'Close an issue'),
				],
			}),
			sub('run', 'View details about workflow runs', {
				subcommands: [
					sub('list', 'List recent workflow runs'),
					sub('view', 'View a summary of a workflow run', {
						options: [
							opt(['--log'], 'View full log for either a run or job'),
							opt(['--log-failed'], 'View the log for any failed steps'),
						],
					}),
					sub('watch', 'Watch a run until it completes'),
					sub('rerun', 'Rerun a failed workflow run', {
						options: [opt(['--failed'], 'Rerun only failed jobs')],
					}),
				],
			}),
			sub('repo', 'Manage repositories', {
				subcommands: [
					sub('view', 'View a repository'),
					sub('clone', 'Clone a repository locally'),
					sub('list', 'List repositories owned by user or org'),
				],
			}),
			sub('release', 'Manage GitHub releases', {
				subcommands: [
					sub('list', 'List releases in a repository'),
					sub('view', 'View information about a release'),
					sub('create', 'Create a new release'),
				],
			}),
			sub('auth', 'Authenticate gh and git with GitHub', {
				subcommands: [
					sub('status', 'Display active account and authentication state'),
					sub('login', 'Authenticate with a GitHub host'),
				],
			}),
		],
	},
	{
		name: 'npm',
		description: 'Node.js package manager',
		subcommands: [
			sub('install', 'Install dependencies', {
				aliases: ['i'],
				options: [
					opt(['-D', '--save-dev'], 'Save package to devDependencies'),
					opt(['-g', '--global'], 'Install package globally'),
					opt(['--legacy-peer-deps'], 'Ignore peer dependency conflicts'),
				],
			}),
			sub('ci', 'Clean install from package-lock.json'),
			sub('run', 'Run a package.json script', {
				args: [
					{ name: 'dev', description: 'Start development server' },
					{ name: 'build', description: 'Build for production' },
					{ name: 'test', description: 'Run test suite' },
					{ name: 'lint', description: 'Run linter' },
					{ name: 'format', description: 'Format source files' },
					{ name: 'typecheck', description: 'Run TypeScript type checker' },
				],
			}),
			sub('test', 'Run the package test script', { aliases: ['t'] }),
			sub('uninstall', 'Remove a package', { aliases: ['rm', 'un'] }),
			sub('update', 'Update packages to latest allowed version'),
			sub('outdated', 'Check for outdated packages'),
			sub('audit', 'Run a security audit', {
				options: [opt(['fix'], 'Automatically install compatible updates')],
			}),
			sub('exec', 'Run a command from a local or remote npm package'),
			sub('version', 'Bump a package version', {
				args: [
					{ name: 'patch', description: 'Increment patch version' },
					{ name: 'minor', description: 'Increment minor version' },
					{ name: 'major', description: 'Increment major version' },
				],
			}),
		],
	},
	{
		name: 'pnpm',
		description: 'Fast, disk-space efficient package manager',
		subcommands: [
			sub('install', 'Install all dependencies', {
				aliases: ['i'],
				options: [
					opt(['--frozen-lockfile'], 'Fail if lockfile needs an update'),
				],
			}),
			sub('add', 'Add a package to dependencies', {
				options: [
					opt(['-D', '--save-dev'], 'Add to devDependencies'),
					opt(['-w', '--workspace-root'], 'Install in workspace root'),
				],
			}),
			sub('remove', 'Remove a package', { aliases: ['rm'] }),
			sub('run', 'Run a defined package script'),
			sub('test', 'Run package tests'),
			sub('build', 'Run build script'),
			sub('dev', 'Run dev script'),
			sub('exec', 'Execute a shell command in scope of a project'),
			sub('dlx', 'Fetch and run a package without installing'),
			sub('update', 'Update packages to their latest version', {
				aliases: ['up'],
			}),
		],
	},
	{
		name: 'yarn',
		description: 'JavaScript package manager',
		subcommands: [
			sub('install', 'Install all project dependencies'),
			sub('add', 'Add packages to dependencies', {
				options: [opt(['-D', '--dev'], 'Add to devDependencies')],
			}),
			sub('remove', 'Remove packages'),
			sub('run', 'Run a defined package script'),
			sub('dev', 'Start development server'),
			sub('build', 'Build for production'),
			sub('test', 'Run tests'),
			sub('upgrade', 'Upgrade packages'),
			sub('workspaces', 'Manage Yarn workspaces'),
		],
	},
	{
		name: 'cargo',
		description: 'Rust package manager and build tool',
		subcommands: [
			sub('build', 'Compile the current package', {
				aliases: ['b'],
				options: [
					opt(
						['--release'],
						'Build artifacts in release mode with optimizations',
					),
					opt(
						['--all-targets'],
						'Build all targets (lib, bins, tests, benches)',
					),
					opt(['-p', '--package'], 'Package to build', { takesValue: true }),
					opt(['--features'], 'Space or comma separated list of features', {
						takesValue: true,
					}),
				],
			}),
			sub('test', 'Run unit and integration tests', {
				aliases: ['t'],
				options: [
					opt(['--lib'], 'Test only this package library'),
					opt(['--test'], 'Test only the specified integration test', {
						takesValue: true,
					}),
					opt(['--workspace'], 'Test all packages in workspace'),
					opt(['--no-run'], 'Compile tests without running them'),
					opt(['--release'], 'Run tests in release mode'),
				],
			}),
			sub('check', 'Analyze package without producing binaries', {
				aliases: ['c'],
				options: [
					opt(['--all-targets'], 'Check all targets'),
					opt(['--workspace'], 'Check all workspace members'),
				],
			}),
			sub('clippy', 'Run Clippy lints on the package', {
				options: [
					opt(['--all-targets'], 'Lint all targets'),
					opt(['--workspace'], 'Lint all workspace packages'),
					opt(['--fix'], 'Automatically apply lint suggestions'),
				],
			}),
			sub('run', 'Run a binary or example of the local package', {
				aliases: ['r'],
				options: [
					opt(['--release'], 'Run in release mode'),
					opt(['--bin'], 'Name of the binary to run', { takesValue: true }),
				],
			}),
			sub('fmt', 'Format all bin and lib files with rustfmt', {
				options: [
					opt(['--check'], 'Run in check mode without modifying files'),
				],
			}),
			sub('add', 'Add dependencies to Cargo.toml'),
			sub('remove', 'Remove dependencies from Cargo.toml'),
			sub('update', 'Update dependencies in Cargo.lock'),
			sub('clean', 'Remove generated build artifacts'),
			sub('doc', 'Build documentation', {
				options: [opt(['--open'], 'Open docs in browser after building')],
			}),
		],
	},
	{
		name: 'tmgr',
		description: 'TMGR task, session, and decision CLI',
		subcommands: [
			sub('status', 'Show current TMGR session and runner status'),
			sub('tasks', 'List and manage TMGR tasks', {
				subcommands: [
					sub('list', 'List tasks in the active workspace'),
					sub('show', 'Show details of a task'),
					sub('create', 'Create a new task'),
					sub('update', 'Update task status or fields'),
				],
			}),
			sub('decisions', 'Manage owner Decisions cards', {
				subcommands: [
					sub('list', 'List pending decisions'),
					sub('answers', 'Read recent answers from the owner'),
				],
			}),
			sub('ask', 'Create a Decisions card for the owner', {
				options: [
					opt(['--title'], 'Short card title', { takesValue: true }),
					opt(['--recommended'], 'Recommended option', { takesValue: true }),
				],
			}),
			sub('attach', 'Attach to a running TMGR terminal session'),
			sub('sessions', 'List active agent and terminal sessions'),
			sub('runner', 'Inspect or manage the TMGR runner daemon', {
				subcommands: [
					sub('status', 'Check runner daemon health'),
					sub('logs', 'View runner logs'),
				],
			}),
			sub('doctor', 'Run diagnostics on local TMGR installation'),
		],
	},
	{
		name: 'ssh',
		description: 'OpenSSH remote login client',
		options: [
			opt(['-i'], 'Identity file (private key)', { takesValue: true }),
			opt(['-p'], 'Port to connect to on remote host', { takesValue: true }),
			opt(['-L'], 'Local port forwarding [bind:]port:host:hostport', {
				takesValue: true,
			}),
			opt(['-R'], 'Remote port forwarding', { takesValue: true }),
			opt(['-D'], 'Dynamic SOCKS proxy port', { takesValue: true }),
			opt(['-N'], 'Do not execute a remote command (port forwarding)'),
			opt(['-f'], 'Go to background before command execution'),
			opt(['-J'], 'Jump host (ProxyJump)', { takesValue: true }),
			opt(['-v'], 'Verbose debugging output'),
			opt(['-A'], 'Enable forwarding of authentication agent'),
		],
	},
	{
		name: 'systemctl',
		description: 'Control the systemd system and service manager',
		options: [
			opt(['--user'], 'Talk to the service manager of the calling user'),
			opt(['--no-pager'], 'Do not pipe output into a pager'),
		],
		subcommands: [
			sub('status', 'Show runtime status of one or more units'),
			sub('start', 'Start (activate) one or more units'),
			sub('stop', 'Stop (deactivate) one or more units'),
			sub('restart', 'Stop and then start one or more units'),
			sub('reload', 'Reload unit configuration without restarting'),
			sub('enable', 'Enable unit to start on boot', {
				options: [opt(['--now'], 'Also start the unit immediately')],
			}),
			sub('disable', 'Disable unit from starting on boot', {
				options: [opt(['--now'], 'Also stop the unit immediately')],
			}),
			sub('daemon-reload', 'Reload systemd manager configuration'),
			sub('list-units', 'List loaded systemd units', {
				options: [
					opt(['--failed'], 'Show only failed units'),
					opt(['--type'], 'Filter by unit type (service, timer)', {
						takesValue: true,
						values: ['service', 'timer', 'socket', 'mount'],
					}),
				],
			}),
		],
	},
	{
		name: 'brew',
		description: 'macOS and Linux package manager (Homebrew)',
		subcommands: [
			sub('install', 'Install a formula or cask', {
				options: [opt(['--cask'], 'Treat named arguments as casks')],
			}),
			sub('uninstall', 'Uninstall a formula or cask', { aliases: ['rm'] }),
			sub('upgrade', 'Upgrade outdated formulae and casks'),
			sub('update', 'Fetch the newest version of Homebrew and formulae'),
			sub('search', 'Search for formulae and casks'),
			sub('info', 'Display brief statistics and info for a formula'),
			sub('list', 'List all installed formulae and casks', {
				options: [
					opt(['--formula'], 'List only formulae'),
					opt(['--cask'], 'List only casks'),
				],
			}),
			sub('services', 'Manage background services with launchctl/systemd', {
				subcommands: [
					sub('list', 'List managed services'),
					sub('start', 'Start a service'),
					sub('stop', 'Stop a service'),
					sub('restart', 'Restart a service'),
				],
			}),
			sub('doctor', 'Check system for potential Homebrew problems'),
			sub('cleanup', 'Remove stale lock files and outdated downloads'),
		],
	},
];

const SPEC_MAP = new Map<string, CliCommandSpec>(
	CLI_SPECS.map((s) => [s.name, s]),
);

const tokenizeInput = (
	input: string,
): { tokens: string[]; endsWithSpace: boolean } => {
	// Only complete the last pipeline/chained command segment
	const sepMatch = input.match(/(?:^|&&|\|\||[;|])\s*([^&|;]*)$/);
	const segment = sepMatch ? sepMatch[1] : input;
	const endsWithSpace = /\s$/.test(segment);
	const trimmed = segment.trimStart();
	if (!trimmed) return { tokens: [], endsWithSpace };

	const tokens: string[] = [];
	let cur = '';
	let quote: '"' | "'" | null = null;
	for (let i = 0; i < trimmed.length; i++) {
		const ch = trimmed[i];
		if (quote) {
			if (ch === quote) quote = null;
			else cur += ch;
		} else if (ch === '"' || ch === "'") {
			quote = ch;
		} else if (/\s/.test(ch)) {
			if (cur) {
				tokens.push(cur);
				cur = '';
			}
		} else {
			cur += ch;
		}
	}
	if (cur) tokens.push(cur);
	return { tokens, endsWithSpace };
};

const matchScore = (query: string, candidate: string): number | null => {
	if (!query) return 80;
	const q = query.toLowerCase();
	const c = candidate.toLowerCase();
	if (c === q) return null; // Already typed completely
	if (c.startsWith(q)) return 200 + q.length * 10 - (c.length - q.length);
	const fuzzy = fuzzyMatch(q, c);
	return fuzzy ? fuzzy.score : null;
};

const findSubcommand = (
	list: readonly CliSubcommandSpec[] | undefined,
	token: string,
): CliSubcommandSpec | undefined =>
	list?.find((s) => s.name === token || s.aliases?.includes(token));

const findOption = (
	list: readonly CliOptionSpec[],
	token: string,
): CliOptionSpec | undefined => list.find((o) => o.names.includes(token));

export const getSpecCandidates = (
	inputLine: string,
	limit = 8,
): SpecCandidate[] => {
	if (
		!inputLine ||
		/^\s/.test(inputLine) ||
		inputLine.trimStart().startsWith('#')
	) {
		return [];
	}

	const { tokens, endsWithSpace } = tokenizeInput(inputLine);
	if (tokens.length === 0) return [];

	// Case 1: Completing top-level command name (single token, no trailing space)
	if (tokens.length === 1 && !endsWithSpace) {
		const prefix = tokens[0];
		const out: SpecCandidate[] = [];
		for (const spec of CLI_SPECS) {
			const score = matchScore(prefix, spec.name);
			if (score === null) continue;
			const suffix = spec.name.toLowerCase().startsWith(prefix.toLowerCase())
				? spec.name.slice(prefix.length)
				: spec.name;
			out.push({
				insertText: suffix + ' ',
				displayText: spec.name,
				description: spec.description,
				kind: 'command',
				score,
			});
		}
		return out.sort((a, b) => b.score - a.score).slice(0, limit);
	}

	const root = SPEC_MAP.get(tokens[0]);
	if (!root) return [];

	const currentToken = endsWithSpace ? '' : tokens[tokens.length - 1];
	const completedTokens = endsWithSpace ? tokens.slice(1) : tokens.slice(1, -1);

	let activeSubcommands = root.subcommands;
	let activeOptions: CliOptionSpec[] = [...(root.options ?? [])];
	let activeArgs = root.args;
	const usedOptions = new Set<CliOptionSpec>();
	let expectingOptionValue: CliOptionSpec | null = null;

	for (const tok of completedTokens) {
		if (expectingOptionValue) {
			expectingOptionValue = null;
			continue;
		}
		if (tok.startsWith('-')) {
			const eqIdx = tok.indexOf('=');
			const flagName = eqIdx === -1 ? tok : tok.slice(0, eqIdx);
			const foundOpt = findOption(activeOptions, flagName);
			if (foundOpt) {
				usedOptions.add(foundOpt);
				if (foundOpt.takesValue && eqIdx === -1) {
					expectingOptionValue = foundOpt;
				}
			}
			continue;
		}
		const matchedSub = findSubcommand(activeSubcommands, tok);
		if (matchedSub) {
			activeSubcommands = matchedSub.subcommands;
			activeOptions = [...(matchedSub.options ?? []), ...(root.options ?? [])];
			activeArgs = matchedSub.args;
		}
	}

	const out: SpecCandidate[] = [];

	const makeInsert = (full: string, addSpace: boolean): string => {
		if (!currentToken) return full + (addSpace ? ' ' : '');
		if (full.toLowerCase().startsWith(currentToken.toLowerCase())) {
			return full.slice(currentToken.length) + (addSpace ? ' ' : '');
		}
		// Fuzzy non-prefix match: caller must know it replaces current token;
		// for simplicity we only emit suffix-appendable matches for options/subcommands
		// unless it's a prefix match. Wait: prefix-only for inline append is safest!
		return full + (addSpace ? ' ' : '');
	};

	const isPrefixCompatible = (full: string): boolean =>
		!currentToken || full.toLowerCase().startsWith(currentToken.toLowerCase());

	// Case 2: Completing value for the previous option
	if (expectingOptionValue?.values && expectingOptionValue.values.length > 0) {
		for (const val of expectingOptionValue.values) {
			if (!isPrefixCompatible(val)) continue;
			const score = matchScore(currentToken, val);
			if (score === null) continue;
			out.push({
				insertText: makeInsert(val, true),
				displayText: val,
				description: `Value for ${expectingOptionValue.names[0]}`,
				kind: 'arg',
				score: score + 20,
			});
		}
		return out.sort((a, b) => b.score - a.score).slice(0, limit);
	}

	// Case 3: Completing options/flags when typing `-` or when no subcommands remain
	const wantOptions =
		currentToken.startsWith('-') ||
		(!activeSubcommands?.length && (!activeArgs?.length || endsWithSpace));

	if (wantOptions) {
		const seenNames = new Set<string>();
		for (const option of activeOptions) {
			if (!option.repeatable && usedOptions.has(option)) continue;
			// Prefer the matching flag name (long if `--`, otherwise primary)
			const matchingName = option.names.find((n) => {
				if (seenNames.has(n)) return false;
				if (!currentToken) return true;
				return n.toLowerCase().startsWith(currentToken.toLowerCase());
			});
			if (!matchingName) continue;
			const score = matchScore(currentToken, matchingName);
			if (score === null) continue;
			seenNames.add(matchingName);
			const display =
				option.names.length > 1 ? `${option.names.join(', ')}` : matchingName;
			out.push({
				insertText: makeInsert(matchingName, true),
				displayText: display,
				description: option.description,
				kind: 'option',
				score: currentToken.startsWith('-') ? score + 30 : score - 15,
			});
		}
	}

	// Case 4: Completing subcommands
	if (activeSubcommands && !currentToken.startsWith('-')) {
		for (const sc of activeSubcommands) {
			if (!isPrefixCompatible(sc.name)) continue;
			const score = matchScore(currentToken, sc.name);
			if (score === null) continue;
			out.push({
				insertText: makeInsert(sc.name, true),
				displayText: sc.name,
				description: sc.description,
				kind: 'subcommand',
				score: score + 25,
			});
		}
	}

	// Case 5: Completing curated argument values (e.g. kubectl get <pods|deployments>)
	if (activeArgs && !currentToken.startsWith('-')) {
		for (const arg of activeArgs) {
			if (!isPrefixCompatible(arg.name)) continue;
			const score = matchScore(currentToken, arg.name);
			if (score === null) continue;
			out.push({
				insertText: makeInsert(arg.name, true),
				displayText: arg.name,
				description: arg.description,
				kind: 'arg',
				score: score + 15,
			});
		}
	}

	return out.sort((a, b) => b.score - a.score).slice(0, limit);
};
