# Privacy

Leftovers has no telemetry and no accounts. What it finds on your machine is shown to you and sent to nobody. This page covers the app, the command-line tool and this website.

## The app and the command-line tool

- **What they read:** git worktrees, running processes and their ports, and Docker containers and volumes. They read these to show them to you, and a scan changes nothing.
- **What stays out:** the environment variables and commands of containers are never stored or shown.
- **What is saved:** the app keeps your settings in a file on your own machine. The command-line tool prints its report and exits.
- **What goes over the network:** one kind of request, to GitHub, to ask which pull requests were merged. It goes through your own `gh`, with the account you signed in to there. It is off until you switch it on in the app or pass `--github` on the command line.

The report contains folder paths, branch names and the command lines of your processes. Read it before you share it, because command lines can contain secrets.

GitHub handles that request under its own privacy statement. Building from source also downloads the code and its dependencies, as with any Rust project.

## This website

This site sets no cookies and has no analytics, forms or advertising. Its one script, on the home page, picks the install command for your system and copies it when you ask. Its script, fonts and images come from the site itself, so opening a page contacts no other service.

Cloudflare hosts the site. To deliver a page it processes the request your browser sends, which includes your IP address, as any web host does. Links to GitHub take you to a site with its own rules. The number of GitHub stars comes from Shields.io. The server asks for it, so your browser never contacts them.

## Questions and changes

The history of this page is in the [repository](https://github.com/m-jovanovic/leftovers), so you can see every change. If something here is unclear or wrong, see [how to get in touch](https://getleftovers.dev/contact).
