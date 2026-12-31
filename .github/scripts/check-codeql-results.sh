#!/usr/bin/env bash
# Fails if a CodeQL analysis found an alert that must block the merge: any
# alert with severity "error", and security alerts with severity high or
# critical (security-severity 7.0 or higher). The analysis job itself always
# succeeds, so the required job depends on this check to see any findings.
#
# If SARIF_ID contains the ID of the uploaded results, the script checks the
# open code scanning alerts on GitHub, so that alerts dismissed there (e.g. as
# "used in tests") don't block the merge. It waits until GitHub has finished
# processing the upload, because the analyze step continues if that takes too
# long. If there is no upload, processing doesn't finish or the alerts can't be
# read, it checks the SARIF files instead, which don't contain any dismissals.
#
# Usage: check-codeql-results.sh <directory with the SARIF files> <category>
# Environment: SARIF_ID, GH_TOKEN, GITHUB_REPOSITORY, GITHUB_REF.
set -euo pipefail

dir="${1:?usage: check-codeql-results.sh <sarif-directory> <category>}"
category="${2:?usage: check-codeql-results.sh <sarif-directory> <category>}"

# Waits until GitHub has processed the upload SARIF_ID. Fails if processing
# fails or takes longer than five minutes.
upload_processed() {
	local status
	for _ in $(seq 30); do
		status=$(gh api "repos/$GITHUB_REPOSITORY/code-scanning/sarifs/$SARIF_ID" --jq .processing_status) || return 1
		case "$status" in
		complete) return 0 ;;
		failed) return 1 ;;
		esac
		sleep 10
	done
	return 1
}

# Prints open alerts in this category that block the ref. Fails if the alerts
# can't be read.
blocking_alerts() {
	local alerts
	# Pass the parameters with -f, so that gh encodes refs such as
	# refs/heads/a&b.
	alerts=$(gh api --paginate --method GET "repos/$GITHUB_REPOSITORY/code-scanning/alerts" \
		-f ref="$GITHUB_REF" -f state=open -f tool_name=CodeQL -F per_page=100) || return 1
	jq -rs --arg category "$category" '
    add // []
    | .[]
    | select(.most_recent_instance.category == $category)
    | select(.rule.severity == "error"
        or (.rule.security_severity_level | IN("high", "critical")))
    | .most_recent_instance as $instance
    | "\($instance.location.path):\($instance.location.start_line): \(.rule.id) (\(.rule.severity), security severity \(.rule.security_severity_level // "none")): \($instance.message.text) \(.html_url)"
  ' <<<"$alerts"
}

# Prints the blocking results from the SARIF files.
blocking_results() {
	shopt -s nullglob
	local files=("$dir"/*.sarif)
	if [[ ${#files[@]} -eq 0 ]]; then
		echo "No SARIF file in $dir" >&2
		return 1
	fi
	# Results without their own level use their rule's default level. Rules are
	# defined in each run's driver and extensions (query packs).
	jq -r '
    .runs[]
    | ([.tool.driver.rules[]?, .tool.extensions[]?.rules[]?]
       | map({key: .id, value: .}) | from_entries) as $rules
    | .results[]?
    | ($rules[.ruleId] // {}) as $rule
    | (.level // $rule.defaultConfiguration.level // "warning") as $level
    | (($rule.properties["security-severity"] // "0") | tonumber) as $severity
    | select($level == "error" or $severity >= 7.0)
    | .locations[0].physicalLocation as $loc
    | "\($loc.artifactLocation.uri // "?"):\($loc.region.startLine // "?"): \(.ruleId) (\($level), security severity \($severity)): \(.message.text)"
  ' "${files[@]}"
}

if [[ -n ${SARIF_ID:-} ]] && upload_processed && blocking=$(blocking_alerts); then
	source="open alerts on GitHub"
else
	echo "Can't read this analysis's alerts from GitHub, checking the SARIF files instead."
	blocking=$(blocking_results)
	source="results of the analysis"
fi

if [[ -n $blocking ]]; then
	echo "CodeQL found alerts that block the merge ($source):"
	echo "$blocking"
	echo "Fix them, or dismiss false positives on GitHub and give a reason."
	exit 1
fi
echo "CodeQL found no alerts that block the merge ($source)."
