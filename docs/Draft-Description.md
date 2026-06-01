# XBook

## Overview

XBook is a Rust application that connects to the X API and loads the user's bookmarks. It displays the list of bookmarks in the main content view of a tabbed user interface.

The view is split into two parts: a main content list view and a small command palette below.

Previous bookmarks are saved in an SQLite database. When the application loads, it checks for new bookmarks to add to the list. These are bookmarks that were not previously loaded by the application.

XBook is a personal tool for a single user; the source may be published on GitHub.

## Keyboard Controls

- The J, K, up arrow, and down arrow keys scroll the list.
- The Enter key displays the contents of the bookmark.
- The Escape key closes the display.
- The J, K, up arrow, and down arrow keys scroll the tweet contents within the tweet view.
- A keyboard shortcut sorts the list ascending and descending according to the creation date of the original post.
