# Privacy

Leftovers has no telemetry and no accounts. What it finds on your machine is shown to you and sent to nobody. This page covers the app, the command-line tool and this website.

## The app and the command-line tool

- **What they read:** git worktrees, running processes and their ports, and Docker containers and volumes. They read these to show them to you, and a scan changes nothing.
- **What stays out:** the environment variables and commands of containers are never stored or shown.
- **What is saved:** the app keeps your settings on your own machine. It also keeps the last results, so that the window has something to show at once: folder paths, branch names, sizes and the reasons, but never the command lines of processes. The results are in the file `last-scan` in the folder `tech.milanjovanovic.leftovers` of your cache folder, next to the messages of the last update. You can delete them at any time. The command-line tool saves nothing.
- **Checking for a new version:** when the app starts, then once a day, and when you press Check for updates, it downloads the public install script from GitHub and reads the latest version number in it. It uses no account and sends nothing about your machine. GitHub sees what any download shows, such as your IP address. This is on until you switch it off in Settings. The command-line tool never does it.
- **Installing a new version:** only when you press "Update and restart". The app shows the command first. It runs that install script, which downloads the new version from GitHub.
- **Checking for merged pull requests:** this asks GitHub through your own `gh`, with the account you signed in to there. It is off until you switch it on in the app or pass `--github` on the command line.

The report contains folder paths, branch names and the command lines of your processes. Read it before you share it, because command lines can contain secrets.

With both checks switched off, the app does not use the network. GitHub handles these requests under its own privacy statement. Building from source also downloads the code and its dependencies, as with any Rust project.

## This website

This site sets no cookies and has no forms or advertising. Its own script, on the home page, picks the install command for your system and copies it when you ask. That script, the fonts and the images come from the site itself.

To see how many people visit, the site uses [Cloudflare Web Analytics](https://www.cloudflare.com/web-analytics/). It adds a small script from Cloudflare that reports the page you opened, the page that linked to it and how fast it loaded. Cloudflare says it uses no cookies or local storage for this and does not fingerprint visitors. This is on the website only. The app and the command-line tool have no analytics.

Cloudflare hosts the site. To deliver a page it processes the request your browser sends, which includes your IP address, as any web host does. Links to GitHub take you to a site with its own rules. The numbers of GitHub stars and downloads come from Shields.io. The server asks for them, so your browser never contacts them.

## Questions and changes

The history of this page is in the [repository](https://github.com/m-jovanovic/leftovers), so you can see every change. If something here is unclear or wrong, see [how to get in touch](https://getleftovers.dev/contact).
