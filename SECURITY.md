# Security policy 🔒

Unibot captures screens and sends clicks on your Mac, so we take security reports seriously.

## Supported versions

Unibot has no releases yet. Only the latest `main` is supported; fixes land there.

## Reporting a vulnerability

**Please do not open a public issue.** Report it privately through GitHub instead:

1. Go to the [Security tab](https://github.com/clh161/unibot/security) and choose **Report a vulnerability**.
2. Describe the problem, the steps to reproduce it, and the impact you expect.

You should get a reply within 7 days. We will keep you updated while we fix it and credit you in the advisory unless you would rather stay anonymous.

## In scope

- Clicks or input reaching a window or app other than the profile's chosen one
- Clicks happening in Preview mode, while paused, or after a profile switch
- Profile, rule or settings files that can make Unibot run code or read or write files outside its data folder
- Data leaving your Mac (Unibot should never send anything over the network)

Bugs in macOS itself, or a game noticing automation, are out of scope.
