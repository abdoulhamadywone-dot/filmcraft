Connecter une IA à Diagnostic Studio (MCP)
==========================================

Diagnostic Studio comprend un serveur MCP : un assistant IA (Claude Desktop, Claude Code, Cursor,
ou toute application compatible MCP) peut piloter le logiciel. Il peut importer des médias, monter,
créer un Reel, ajouter un masque IA, supprimer un arrière-plan, exporter, prendre une capture de
l'écran du logiciel, etc. Chaque action passe par les mêmes commandes que les menus, et chacune
s'annule avec Ctrl+Z.

1. Autoriser l'IA dans le logiciel
----------------------------------
Ouvrez Diagnostic Studio ▸ Réglages (Settings) ▸ AI Integrations, cochez
« Let AI agents use this window », puis cliquez sur OK.

2. Le programme à déclarer dans votre application d'IA
------------------------------------------------------
Il est installé à côté du logiciel :

  Windows : C:\Users\<vous>\AppData\Local\Programs\Diagnostic Studio\diagnostic-studio-cli.exe
            (ou C:\Program Files\Diagnostic Studio\diagnostic-studio-cli.exe pour tous les utilisateurs)
  Mac     : /Applications/Diagnostic Studio.app/Contents/MacOS/diagnostic-studio-cli
  Linux   : /usr/bin/diagnostic-studio-cli  (ou le dossier de l'archive .tar.gz)

3. Exemple : Claude Desktop
---------------------------
Claude Desktop ▸ Réglages ▸ Développeur ▸ Modifier la configuration, puis ajoutez :

  Windows :
  {
    "mcpServers": {
      "diagnostic-studio": {
        "command": "C:\\Users\\<vous>\\AppData\\Local\\Programs\\Diagnostic Studio\\diagnostic-studio-cli.exe",
        "args": ["mcp"]
      }
    }
  }

  Mac :
  {
    "mcpServers": {
      "diagnostic-studio": {
        "command": "/Applications/Diagnostic Studio.app/Contents/MacOS/diagnostic-studio-cli",
        "args": ["mcp"]
      }
    }
  }

Redémarrez Claude Desktop. Demandez-lui par exemple : « Crée un Reel TikTok avec les vidéos du
dossier Vidéos/Tournage, supprime l'arrière-plan du premier plan et exporte en MP4 ».

Claude Code : claude mcp add diagnostic-studio -- "<chemin du programme>" mcp

Bon à savoir
------------
* Si le logiciel est fermé, le serveur peut l'ouvrir tout seul (réglage « When Diagnostic Studio
  Is Closed » dans la même page), ou travailler sans fenêtre : `diagnostic-studio-cli mcp --headless`.
* Les commandes d'IA du logiciel : `roto.subjectMask` (masque de sujet suivi image par image),
  `roto.removeBackground` (garder le sujet, rendre l'arrière-plan transparent), `reels.new`
  (nouveau Reel 9:16, 1:1, 4:5, 16:9…). La liste complète : `diagnostic-studio-cli commands`.
* Le serveur n'est pas encore limité à certains dossiers : l'IA peut lire et écrire les fichiers
  que vous pouvez lire et écrire. N'autorisez que des assistants de confiance.
