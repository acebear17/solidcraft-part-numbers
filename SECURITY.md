# Security policy

## Reporting a vulnerability

Please report security problems **privately**, through GitHub:

1. Open the repository's **Security** tab.
2. Choose **Report a vulnerability** (or go straight to
   <https://github.com/acebear17/solidcraft-part-numbers/security/advisories/new>).
3. Describe the problem, the version or commit, and the steps or files that reproduce it.

Do not open a public issue, pull request or discussion for a security problem, and do not post
exploit details anywhere public before a fix is released. Reports sent any other way are
redirected to the private form.

You will get an answer in the advisory thread. When the problem is confirmed, the fix is
prepared in a private fork linked to the advisory, released, and then the advisory is published.
Reporters are credited by GitHub handle unless they ask not to be.

## Supported versions

The plugin is before 1.0. Only the latest release gets security fixes.

## Scope

In scope: anything in this repository, for example

- reading registry files, `config.json` or CSV imports that are malformed or hostile
  (crashes, hangs, unbounded memory, writing outside the registry folder);
- user-supplied regular expressions and other scheme settings;
- getting past the owner check, so that another install can write to a registry it does not own;
- the build, packaging and release scripts, and the GitHub workflows.

Out of scope: problems in SolidCraft itself or its plugin host. Report those privately to the
SolidCraft project. If you are not sure which side a problem is on, report it here and it will
be passed on.
