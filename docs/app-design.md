# Factorio Server ReFactored · App design

[Try the viewer prototype](https://www.figma.com/proto/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-66&scaling=scale-down-width) · [Open the Figma canvas](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=0-1) · [Read the Rust migration plan](rust-migration.md)

This guide covers the proposed interface. Figma uses sample accounts, credentials, worlds and telemetry. Its inputs and confirmations simulate selected paths. The server must independently enforce access rules and validate changes.

## Access rules

| Setting | Default | Effect |
| --- | --- | --- |
| Require viewer password | Off | Anyone on the allowed network for a shared server can open the read-only panel. When enabled, require that server’s viewer password before returning data. |
| Admin sign-in | Required | Use a personal manager account to make changes. A viewer password never grants administrative rights. |
| Server 2FA | Off | One switch applies to all manager accounts on the selected server. When enabled, verify a second factor at sign-in. |
| Game password | Separate | Controls joining Factorio. It cannot unlock the panel or grant a manager role. |

Use at least **8 characters** for a new or changed password, including temporary passwords. Keep existing private servers private. Opening a shared panel without a password does not expand the network allowlist. Recheck access on server changes, policy changes and WebSocket connections. Invalidate affected viewer sessions when the password is enabled or rotated.

## Walk through an admin request

**First run.** Create the first owner locally on the host. Only an uninitialized installation offers this step. The owner can review requests immediately. No email service is needed.

1. As a viewer, open **Become an admin** from the header or admin sign-in dialog. Choose a unique username, enter a password of at least eight characters, confirm it and select **Send request**. The new account stays pending with no management permissions.
2. Share only the six-digit code with an existing admin in a trusted private conversation. Never send the password. The code is valid once, for 15 minutes, on the requested server.
3. As an existing admin, open **Admin panel → Users → New admin requests**. Confirm that you know the sender through that conversation. Choose **Verify code** for the matching username and enter the digits on the keypad. A matching code links the conversation to a request. The admin still decides whether to trust the requester.
4. Review the permissions, verify your own admin credentials and select **Approve admin** or **Decline**. Approval activates only the pending account on that server. It cannot change an existing account by matching its name.
5. As the requester, open **Request status → Admin sign in** and use the new credentials. If the server requires 2FA, enroll an authenticator and verify a fresh code before accessing admin tools. The approval code cannot serve as a sign-in factor.

### Try it in Figma

Use a single prototype session to switch roles. The name and password fields are examples. Submit Mira’s sample request, select **Done**, then use **Admin sign in → Sign in** to review it as the owner. Enter **482917** on the keypad. Vega’s preloaded example uses **713608**. After approving Mira, sign out and check **Request status** as the viewer.

Try **Preview expiry** on the pending screen or enter three incorrect codes. Both leave the user without management access. Restart the prototype to reset its examples. The clock and credential fields are simulated. No credentials or real accounts are created. See the [implementation and test requirements](rust-migration.md#admin-requests).

## Screen index

Each link opens the corresponding frame in Figma. The dashboard has separate viewer and administrator versions. Dialogs below are grouped by the task that opens them.

### Dashboard

| Screen | Viewer | Admin | Purpose |
| --- | --- | --- | --- |
| Overview | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-66) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=8-11) | See uptime, server health, players and recent activity. |
| Player map · Mira | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-374) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=7-2) | Locate the selected player on the current surface. |
| Player map · Atlas | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-1011) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=8-662) | Inspect Atlas and the map selection. |
| Player map · Vega | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-1241) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=8-860) | Inspect Vega and the map selection. |
| Player map · Flint | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-1471) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=8-1058) | Inspect Flint and the map selection. |
| Production | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-604) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=8-287) | Compare production and consumption over time. |
| Resources | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=28-1102) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=28-496) | Inspect ore, coal, stone and plate flows. |
| Research | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-507) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-146) | Browse active, queued and completed technologies. |
| Mods | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=31-476) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=31-336) | Inspect the mod list. Admins can stage changes and review updates. |
| Saves & Backups | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=31-534) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=31-406) | Browse save history. Admins can generate maps and manage files. |
| Server settings | [Viewer](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1044) | [Admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-856) | Read safe settings. Admins set viewer access, VPN, server 2FA and game limits. |

### Viewer access and requests

| Figma frame | Purpose |
| --- | --- |
| [Viewer sign-in](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-690) | Enter the optional server-specific viewer password. Sign out after enabling it to preview this screen. |
| [Admin sign-in](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1416) | Use an account password and the server’s second factor when enabled. |
| [Create the server owner](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=54-687) | Initialize the first owner locally without an approval request. |
| [Become an admin](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-725) | Choose a username and confirm the password for a pending account. |
| [Request pending](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-760) | Share a private one-time code. The code disappears after verification. |
| [Request status](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-786) | Check the decision without accessing the admin queue. |
| [New admin requests](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-803) | Review usernames, request ages and decisions. The queue never reveals passwords or codes. |
| [Verify Mira](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-868) | Enter the six-digit code for a newly submitted request. |
| [Verify Vega](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-924) | Try a separate, preloaded request with its own code and attempt counter. |
| [Approve or decline Mira](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=55-616) | Confirm the admin’s identity and decide on Mira’s verified request. |
| [Approve or decline Vega](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=55-713) | Review the scope of Vega’s requested permissions and record the decision. |
| [Invalid code](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=55-810) | Explain expiry or lockout and how to request a fresh code. |
| [First admin sign-in](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=56-655) | Sign in with the approved account’s own username and password. |
| [Set up two-factor authentication](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=56-692) | When server 2FA is on, pair an authenticator and verify its first code. |

### Server policies and VPN

| Figma frame | Purpose |
| --- | --- |
| [Require viewer password](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-632) | Set and confirm the password for read-only access. |
| [Allow password-free viewing](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=47-669) | Remove the viewer prompt while keeping network and admin restrictions. |
| [Turn on 2FA](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1246) | Confirm second-factor enrollment for all manager accounts on this server. |
| [Turn off 2FA](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1288) | Verify the administrator before removing the second-factor requirement. |
| [Monitor a VPN](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=29-414) | Select a network to inspect. This only changes the local display. |
| [Server VPN](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=29-477) | Choose the server’s sharing interface from the admin settings. |

### Administration and accounts

| Figma frame | Purpose |
| --- | --- |
| [Server directory](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=36-508) | Inspect the host’s games and open setup, map generation or Users. |
| [User administration](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-612) | Manage roles, account bans and passwords. Open the request queue and see the current server’s 2FA policy. |
| [Promote](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1078) | Confirm administrative permissions for an existing account. |
| [Demote](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1120) | Return a manager to read-only access. |
| [Ban account](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1162) | Block manager sign-in and end the account’s sessions. |
| [Unban account](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1204) | Reinstate sign-in under the current server policy. |
| [Change password](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1330) | Set a temporary password and verify the administrator. |
| [Password changed](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=39-1390) | Explain session revocation and the password change at next sign-in. |

### Server creation

| Figma frame | Purpose |
| --- | --- |
| [1 · Server details](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=36-714) | Choose a name, version, ports, memory limit and startup behavior. |
| [2 · Access and mods](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=36-935) | Select VPN, game access, viewer password policy, server 2FA and modpack. |
| [2 · Set viewer password](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=49-616) | Configure the new server’s viewer password independently of the current server. |
| [3 · Starting world](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=36-1143) | Choose a new map, a save upload or a backup copy. See the map tabs below. |
| [3 · Upload a save](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-583) | Check an example ZIP, version and required mods. |
| [3 · Copy a backup](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-745) | Choose the source instance, backup and destination save name. |
| [4 · Review server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-918) | Check the active policies, network, mods and first save before creating files. |
| [5 · Server created](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-1111) | Inspect completed steps and start the new instance. |
| [5 · Running](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-1301) | Review startup checks, RCON readiness and connection information. |

### Map generator

| Screen | Existing server | New server | Purpose |
| --- | --- | --- | --- |
| Resources | [Existing server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-536) | [New server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-1661) | Choose the seed and preset, then compare frequency, size and richness. |
| Terrain | [Existing server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-1077) | [New server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-2222) | Adjust lakes and trees and inspect terrain. |
| Enemies | [Existing server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-1270) | [New server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-2435) | Set enemy base distribution, starting area and peaceful mode. |
| Advanced | [Existing server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-1467) | [New server](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=37-2652) | Check dimensions, preview resolution and mod count. |

### Map previews and results

| Figma frame | Purpose |
| --- | --- |
| [Terrain preview](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-1491) | Expand the sample terrain and inspect its seed. |
| [Confirm creation](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-1503) | Confirm that the selected existing game must save and stop before generation. |
| [Map created](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=38-1533) | Return to the save list with the new world available. |
| [Earlier map dialog](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-986) | Archived design reference. The current New map button opens the full generator. |

### Game controls

| Figma frame | Purpose |
| --- | --- |
| [Saved](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-508) | Check the save name and size without stopping the game. |
| [Restart](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-526) | Review player disconnection and save behavior before restarting. |
| [Stop](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-552) | Save before stopping. Cancel shutdown if the save is unconfirmed. |
| [Start](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-578) | Check the selected save and memory limit before starting. |

### Mods

| Figma frame | Purpose |
| --- | --- |
| [Installed mod](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1547) | Inspect the selected version, category, update and enabled state. |
| [Dependencies and conflicts](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-796) | Check requirements for the selected mod. |
| [Mod portal](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-604) | Browse sample mods for installation. |
| [Available updates](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-639) | Compare installed and available versions. |
| [Modpacks and presets](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-669) | Choose a saved set or create a preset. |
| [Sync from save](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-699) | Compare the save’s required mods with the installed set. |
| [Mod settings](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-731) | Adjust supported settings and identify restart requirements. |
| [Review mod changes](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-763) | Check dependencies, backup and restart options. |
| [Upload a mod](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-824) | Select a mod archive and check compatibility. |

### Save files and backups

| Figma frame | Purpose |
| --- | --- |
| [Save details](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1585) | Inspect the selected file, world, size and timestamp. |
| [Backup history](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-845) | Browse available backups as a viewer. |
| [Manage backups](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-882) | Review backups and choose one to restore as an admin. |
| [Backup schedule](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-921) | Set frequency and retention for automatic backups. |
| [Back up now](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-960) | Confirm the source file and estimated size. |
| [Load save](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1022) | Review which world will start and the impact on players. |
| [Save a copy](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1042) | Name a separate copy without stopping the current world. |
| [Upload a save](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1063) | Check a save archive before importing it. |
| [Download save](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1084) | Confirm the download of an existing ZIP. |
| [Restore backup](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=33-1104) | Restore to a new save while preserving the original. |

### Research details

| Figma frame | Purpose |
| --- | --- |
| [Worker robot speed 3](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1192) | Inspect the completed speed upgrade. |
| [Worker robot speed 4](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1229) | Inspect the current research and required science packs. |
| [Worker robot speed 5](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1266) | Review prerequisites for the queued speed upgrade. |
| [Worker robot cargo size 1](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1305) | Inspect the completed carrying capacity bonus. |
| [Worker robot cargo size 2](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1340) | Review the first queued capacity upgrade. |
| [Worker robot cargo size 3](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-1377) | Compare requirements for the later capacity upgrade. |

### Shared design assets

| Figma frame | Purpose |
| --- | --- |
| [Server navigation](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=6-2) | Default and selected states for the six dashboard tabs. |
| [Game icons](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=28-290) | Reference artwork for technologies, science packs and materials. |
| [Map icons](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=35-508) | Reference artwork for resources, trees, liquids and enemies. |
| [Server / Flat 10](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=26-233) | Selected app logo. |
| [Logo concepts](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=17-195) | Initial logo options. |
| [Logo combinations](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=26-225) | Server and wireless variants. |
| [Production reference](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=1-10) | Original visual reference for production and consumption charts. |
