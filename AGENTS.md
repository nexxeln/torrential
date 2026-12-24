This repo is a Fork of a project called torrential.

I am forking it to extend the project with multi user support, and jellyfin support + some other features and tweaks.

It is written in a programming language called blood. Use `blood guide` to learn it.

Ignore the "crates" folder. That was the old version of the program written in rust.

# Deployment

This repo is intended to be built for deployment on a seedbox (remote vm).

It will run as part of a docker compose system running this, jellyfin, and potentially prowalerr.

# Authentication

Right now torrential does not enforce any authenticion besides a pairing code system.

We need to create a whole new auth system that allows multi user support + an admin page for management.

Torrential will handle the auth for itself + setting up the jellyfin users / libraries with the same password.

# Library

Torrential works great for viewing on a local device but casting to a TV when its running on a seedbox is not viable.
To resolve this use case, we will enhance the download functionality of torrential to add movies to a jellyfin media collection

We will have the torrential server talk to jellyfin to manage everything

We will use hardlinks and specific jellyfin libraries per-user to limit which movies they see.
