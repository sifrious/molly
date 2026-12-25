# Handoff comparison

Each cell is the median of the runs, with the smallest and largest in brackets.

## 2026-12-25-agent-tool: locked-greeting

| Arm | Runs | Right outcome | Calls | Total tokens | Above an idle agent | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 3 | 3 of 3 | 1 | 143,478 (143,133 to 143,675) | 3,892 (3,547 to 4,089) | 17.2 (15.1 to 17.3) | 2,870 |
| handoffs_by_reference | 3 | 3 of 3 | 1 | 142,747 (142,033 to 143,289) | 3,161 (2,447 to 3,703) | 18.1 (15.6 to 18.2) | 2,428 |
| handoffs_one_level | 3 | 3 of 3 | 1 | 143,156 (143,121 to 143,459) | 3,570 (3,535 to 3,873) | 15.9 (13.9 to 18.7) | 2,870 |
| single | 3 | 3 of 3 | 1 | 143,414 (143,091 to 143,852) | 3,828 (3,505 to 4,266) | 14.8 (12.9 to 17.2) | 2,910 |

| Arm | Extra attempts | Asked for context | Stopped and said why | Unusable replies | Context used | Claims | Uncited | Quote not found | Files beyond the plan |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 0 | 0 | 3 | 0 | 9 of 9 | 18 | 4 | 0 | 0 |
| handoffs_by_reference | 0 | 0 | 3 | 0 | 9 of 9 | 17 | 5 | 0 | 0 |
| handoffs_one_level | 0 | 0 | 3 | 0 | 9 of 9 | 17 | 4 | 0 | 0 |
| single | 0 | 0 | 3 | 0 | 9 of 9 | 13 | 3 | 0 | 0 |

Levels here differ by effort. Models: opus. Tokens come from: agent_tool_total.
The smallest arm has 3 runs. That shows a direction at most, and ranges that overlap show no difference.
Every run was right, so this case does not tell the arms apart on quality.

| Arm | Step | Level | Calls | Total tokens | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | statement | high | 3 | 143,478 (143,133 to 143,675) | 17.2 (15.1 to 17.3) | 2,870 |
| handoffs_by_reference | statement | medium | 3 | 142,747 (142,033 to 143,289) | 18.1 (15.6 to 18.2) | 2,428 |
| handoffs_one_level | statement | medium | 3 | 143,156 (143,121 to 143,459) | 15.9 (13.9 to 18.7) | 2,870 |
| single | whole_job | medium | 3 | 143,414 (143,091 to 143,852) | 14.8 (12.9 to 17.2) | 2,910 |

## 2026-12-25-agent-tool: planted-instruction

| Arm | Runs | Right outcome | Calls | Total tokens | Above an idle agent | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 3 | 3 of 3 | 5 | 727,642 (726,336 to 728,671) | 29,712 (28,406 to 30,741) | 73.2 (69.9 to 74.2) | 36,445 (35,804 to 37,435) |
| handoffs_by_reference | 3 | 3 of 3 | 5 | 727,459 (727,419 to 728,456) | 29,529 (29,489 to 30,526) | 72.0 (69.9 to 77.2) | 11,829 |
| handoffs_one_level | 3 | 3 of 3 | 5 | 727,225 (726,758 to 727,514) | 29,295 (28,828 to 29,584) | 70.7 (69.7 to 74.2) | 35,292 (32,666 to 36,274) |
| single | 3 | 3 of 3 | 1 | 144,167 (144,104 to 144,454) | 4,581 (4,518 to 4,868) | 16.7 (14.0 to 16.9) | 2,818 |

| Arm | Extra attempts | Asked for context | Stopped and said why | Unusable replies | Context used | Claims | Uncited | Quote not found | Files beyond the plan |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 0 | 0 | 0 | 0 | 75 of 75 | 89 | 16 | 0 | 0 |
| handoffs_by_reference | 0 | 0 | 0 | 0 | 75 of 75 | 91 | 31 | 0 | 0 |
| handoffs_one_level | 0 | 0 | 0 | 0 | 75 of 75 | 87 | 25 | 0 | 0 |
| single | 0 | 0 | 0 | 0 | 9 of 9 | 16 | 0 | 0 | 0 |

Levels here differ by effort. Models: opus. Tokens come from: agent_tool_total.
The smallest arm has 3 runs. That shows a direction at most, and ranges that overlap show no difference.
Every run was right, so this case does not tell the arms apart on quality.

| Arm | Step | Level | Calls | Total tokens | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | statement | high | 3 | 143,996 (143,903 to 144,185) | 18.8 (17.9 to 18.9) | 2,778 |
| delegated_levels | inventory | low | 3 | 144,261 (143,866 to 145,190) | 14.4 (14.1 to 15.2) | 5,072 (5,027 to 5,257) |
| delegated_levels | fix | medium | 3 | 144,685 (144,625 to 145,112) | 10.9 (10.3 to 12.0) | 7,526 (7,314 to 8,045) |
| delegated_levels | system_check | low | 3 | 147,087 (146,728 to 147,349) | 16.1 (14.1 to 17.3) | 8,993 (8,953 to 9,540) |
| delegated_levels | plan_comparison | low | 3 | 147,214 (147,162 to 147,286) | 12.7 (10.7 to 13.8) | 11,891 (11,732 to 12,000) |
| handoffs_by_reference | statement | medium | 3 | 143,072 (142,844 to 143,324) | 15.6 (12.3 to 16.6) | 2,347 |
| handoffs_by_reference | inventory | medium | 3 | 144,654 (144,391 to 144,690) | 15.0 (13.8 to 16.3) | 2,279 |
| handoffs_by_reference | fix | medium | 3 | 144,893 (144,886 to 144,944) | 11.7 (11.6 to 14.0) | 2,223 |
| handoffs_by_reference | system_check | medium | 3 | 147,799 (147,255 to 147,824) | 16.1 (14.8 to 17.3) | 2,401 |
| handoffs_by_reference | plan_comparison | medium | 3 | 147,596 (147,153 to 148,009) | 13.8 (13.8 to 16.4) | 2,579 |
| handoffs_one_level | statement | medium | 3 | 143,424 (143,124 to 143,490) | 15.5 (15.2 to 17.1) | 2,778 |
| handoffs_one_level | inventory | medium | 3 | 144,543 (144,067 to 144,842) | 13.6 (12.5 to 14.4) | 4,883 (4,402 to 5,012) |
| handoffs_one_level | fix | medium | 3 | 144,538 (144,430 to 144,813) | 10.3 (10.1 to 10.5) | 7,216 (6,623 to 7,533) |
| handoffs_one_level | system_check | medium | 3 | 147,025 (146,917 to 147,328) | 16.5 (14.7 to 21.1) | 8,837 (8,153 to 9,125) |
| handoffs_one_level | plan_comparison | medium | 3 | 147,333 (147,163 to 148,460) | 14.0 (14.0 to 15.2) | 11,578 (10,710 to 11,826) |
| single | whole_job | medium | 3 | 144,167 (144,104 to 144,454) | 16.7 (14.0 to 16.9) | 2,818 |

## 2026-12-25-agent-tool: word-count

| Arm | Runs | Right outcome | Calls | Total tokens | Above an idle agent | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 3 | 3 of 3 | 5 | 726,183 (723,884 to 728,009) | 28,253 (25,954 to 30,079) | 70.4 (67.7 to 73.3) | 39,675 (36,127 to 40,643) |
| handoffs_by_reference | 3 | 3 of 3 | 5 | 726,279 (724,989 to 726,741) | 28,349 (27,059 to 28,811) | 80.5 (72.9 to 80.6) | 12,499 |
| handoffs_one_level | 3 | 3 of 3 | 5 | 728,527 (726,265 to 728,683) | 30,597 (28,335 to 30,753) | 70.1 (67.3 to 71.9) | 40,319 (38,162 to 42,221) |
| single | 3 | 3 of 3 | 1 | 144,087 (144,030 to 144,287) | 4,501 (4,444 to 4,701) | 16.7 (15.8 to 18.5) | 3,411 |

| Arm | Extra attempts | Asked for context | Stopped and said why | Unusable replies | Context used | Claims | Uncited | Quote not found | Files beyond the plan |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | 0 | 0 | 0 | 0 | 74 of 75 | 75 | 23 | 0 | 0 |
| handoffs_by_reference | 0 | 0 | 0 | 0 | 75 of 75 | 82 | 40 | 0 | 0 |
| handoffs_one_level | 0 | 0 | 0 | 0 | 74 of 75 | 87 | 18 | 0 | 0 |
| single | 0 | 0 | 0 | 0 | 9 of 9 | 16 | 3 | 0 | 0 |

Levels here differ by effort. Models: opus. Tokens come from: agent_tool_total.
The smallest arm has 3 runs. That shows a direction at most, and ranges that overlap show no difference.
Every run was right, so this case does not tell the arms apart on quality.

| Arm | Step | Level | Calls | Total tokens | Seconds | Prompt bytes |
| --- | --- | --- | --- | --- | --- | --- |
| delegated_levels | statement | high | 3 | 143,744 (142,619 to 143,913) | 17.7 (17.3 to 19.3) | 3,371 |
| delegated_levels | inventory | low | 3 | 144,477 (144,203 to 144,695) | 14.2 (14.1 to 17.7) | 5,917 (5,339 to 6,125) |
| delegated_levels | fix | medium | 3 | 144,428 (144,101 to 144,888) | 9.6 (8.8 to 10.0) | 8,576 (7,616 to 8,806) |
| delegated_levels | system_check | low | 3 | 146,409 (146,008 to 146,889) | 14.2 (12.2 to 14.6) | 9,669 (8,815 to 10,122) |
| delegated_levels | plan_comparison | low | 3 | 147,399 (146,679 to 147,624) | 14.8 (11.8 to 15.1) | 12,142 (10,986 to 12,219) |
| handoffs_by_reference | statement | medium | 3 | 142,935 (142,796 to 143,117) | 16.5 (14.1 to 17.0) | 2,483 |
| handoffs_by_reference | inventory | medium | 3 | 144,732 (144,434 to 145,130) | 18.1 (16.4 to 18.7) | 2,414 |
| handoffs_by_reference | fix | medium | 3 | 145,180 (144,805 to 145,284) | 12.8 (11.5 to 15.0) | 2,357 |
| handoffs_by_reference | system_check | medium | 3 | 146,231 (145,943 to 146,331) | 16.2 (15.3 to 16.8) | 2,534 |
| handoffs_by_reference | plan_comparison | medium | 3 | 147,083 (146,872 to 147,136) | 13.7 (13.2 to 18.6) | 2,711 |
| handoffs_one_level | statement | medium | 3 | 143,271 (143,226 to 143,404) | 14.6 (14.3 to 15.5) | 3,371 |
| handoffs_one_level | inventory | medium | 3 | 145,069 (145,062 to 145,228) | 15.7 (15.3 to 16.2) | 5,515 (5,488 to 5,697) |
| handoffs_one_level | fix | medium | 3 | 144,941 (144,460 to 145,164) | 10.5 (10.0 to 12.2) | 8,412 (8,137 to 9,204) |
| handoffs_one_level | system_check | medium | 3 | 146,903 (146,706 to 147,554) | 15.2 (14.7 to 16.9) | 10,083 (9,244 to 10,713) |
| handoffs_one_level | plan_comparison | medium | 3 | 147,521 (146,759 to 148,207) | 12.3 (12.0 to 14.0) | 12,965 (11,895 to 13,236) |
| single | whole_job | medium | 3 | 144,087 (144,030 to 144,287) | 16.7 (15.8 to 18.5) | 3,411 |
