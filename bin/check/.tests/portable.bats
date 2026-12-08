#!/usr/bin/env bats
# Copyright (c) 2026 Joseph Hale
# SPDX-License-Identifier: MPL-2.0

setup() {
	PORTABLE="$BATS_TEST_DIRNAME/../portable"
	EXAMPLES="$BATS_TEST_DIRNAME/portable"
}

@test "names every example in rejected.bash.txt" {
	local examples="$EXAMPLES/rejected.bash.txt"
	run "$PORTABLE" <<<"$examples"

	[ "$status" -eq 1 ]
	local number
	for number in $(grep -nv -e '^#' -e '^$' "$examples" | cut -d: -f1); do
		if [[ "$output" != *"$examples:$number:"* ]]; then
			echo "not rejected: ${examples##*/}:$number"
			return 1
		fi
	done
}

@test "accepts every example in accepted.bash.txt" {
	run "$PORTABLE" <<<"$EXAMPLES/accepted.bash.txt"

	echo "$output"
	[ "$status" -eq 0 ]
}

@test "accepts empty input" {
	run "$PORTABLE" </dev/null

	[ "$status" -eq 0 ]
}
