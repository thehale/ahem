#!/usr/bin/env bats
# Copyright (c) 2026 Joseph Hale
# SPDX-License-Identifier: MPL-2.0

setup() {
	REPO="$(cd "$BATS_TEST_DIRNAME/../../.." && pwd)"

	unset "${!GIT_@}"

	cd "${BATS_TEST_TMPDIR:?}"
}

@test "points git at the hooks in bin/.hooks" {
	git init --quiet .
	mkdir -p bin/.hooks

	run "$REPO/bin/prepare/add-git-hooks"

	[ "$status" -eq 0 ]
	[ "$(git config core.hooksPath)" = 'bin/.hooks' ]
}

@test "leaves git's own hooks in use when there is no bin/.hooks" {
	git init --quiet .

	run "$REPO/bin/prepare/add-git-hooks"

	[ "$status" -eq 0 ]
	[ -z "$(git config core.hooksPath)" ]
}

@test "leaves a directory that is not a repository alone" {
	mkdir plain
	cd plain

	run "$REPO/bin/prepare/add-git-hooks"

	[ "$status" -eq 0 ]
	[[ "$output" == *"Not a git repository"* ]]
}
