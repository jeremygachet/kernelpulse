# Security policy

## Reporting a vulnerability

Do not open a public issue for a security problem. Use the private reporting channel of the repository: on <https://github.com/jeremygachet/kernelpulse>, open the **Security** tab and choose **Report a vulnerability**.

Please include the version, the operating system, the steps to reproduce and the impact you observed. Do not include real secrets or personal data in the report.

## Supported versions

Only the latest published release is supported. Fixes are released as a new version; older versions are not patched.

## Response time

This is a personal open-source project. The target is an acknowledgement within 7 days and a first assessment within 30 days. A fix is published as soon as it is ready; the report is then disclosed together with the fix.

## Scope

KernelPulse is a lightweight process monitor. It is **not** an antivirus, an intrusion detection system or a security product: it does not detect or block malware, and its verdicts about a process are information, not a guarantee.

In scope: vulnerabilities in KernelPulse itself, for example the handling of stored API keys, the local communication between the interface and the collector, the update and release artefacts, or the data sent to AI providers.

Out of scope: weaknesses of the operating system, of third-party AI services, or of a machine that is already compromised.

## Acknowledgements

Reporters who help improve the security of KernelPulse are thanked in the release notes, unless they prefer to stay anonymous.
